# Budget dialog (`cWinBudgetDlg`) and the event owner's icon (`cTutorialIcon`)

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/{budget.rs, tutorial_icon.rs, hud.rs, command.rs, house.rs, art.rs, lib.rs}`
  - `crates/sims-game/src/{hud.rs, main.rs, game/{budget_dialog.rs, event_icon.rs, commands.rs, dialogs.rs, drawing.rs, mod.rs, opening.rs, pointer.rs, ticking.rs, tests.rs}}`
  - `crates/sims-game/tests/integration/{budget.rs, event_icon.rs, main.rs}`
- **Track:** 1.91 VM→UI parity audit, P1 items.

Public API changes:

- `sims_ui::budget` (new): `Strings`, `Figures`, `BudgetDialog` (with `figures`), `Layout`, `load_art`, `clean_room_art`;
- `sims_ui::tutorial_icon` (new): `home`, `Grid`, `Picture`, `load`, `draw`;
- `sims_ui::command::Command::OpenBudget`;
- `sims_ui::house::Tuning::architecture`;
- `sims_game::Game::{budget_dialog, budget_open, event_icon_rect, event_icon_picture}`;
- `sims_game::hud::Hud::{house_tuning, lot_values, shows_anchored_dialog}`.

Nothing in `sims-vm` or `sims-sim` changes. `Saved::FORMAT`, `PROTOCOL_VERSION`, the snapshot formats and `crates/sims-game/tests/ratchet.txt` are unchanged. Neither window writes to the world.

## Decision 1: the Budget dialog opens from the funds box, residential lots only, outside the edit budget

The live panel's command handler (`0x53a2c3`) opens the dialog at `0x53a757` when:

- the control is the funds box (`[panel+0x108]`, a `cTSWinBtn`);
- global 32 is 0;
- the lot is residential (`0x40745f`, zoning of global 10 is 1).

It then plays `UI_whoosh`, builds the dialog (ctor `0x501f9f`, Init `0x50202d`) and centres it, truncating. It holds the pause button with `0x4d3d98(1)`, runs `DoModal` (`0x4f6b95`), and releases the button with `0x4d3d98(0)`.

The funds box's hit window is the measured box: its width is the font-10 width of the widest funds string the panel sizes for, its height is one font-10 line, and its right edge is at x 178, top y 158. The port adds a `Kind::Area` panel item with `Command::OpenBudget` and fits its rectangle the same way. The money text drawn over it is unchanged.

The port fires panel buttons on the press, so the dialog opens on the press; the original opens it on the click. While it is open, `Game::modal_reader_open` holds the lot exactly as Help Topics does:

- ticks are held;
- the pause button reads held;
- presses behind it, the wheel and other keys are swallowed.

Two cases where it stays shut:

- **Co-op.** It never opens in co-op, starting or running. A shared lot runs on for every player, so the dialog would show a held pause button over a running lot and figures going stale. One already open closes when co-op starts, and on a co-op snapshot restore.
- **A held drag.** It does not open while a Buy or Build drag still holds the pointer, after a missed release, because ending that drag would change the lot.

## Decision 2: layout and content come from `STR#` 146 and the dialog's row table

**Rows.** The dialog has 20 rows (`dlg+0xdc+4*i`). Each has an indent, `[0,0,0,1,1,0,0,1,1,1,1,2,2,1,0,0,0,0,0,0]`, and a font size, `[16,10,12,10,10,10,12,10,10,10,10,9,9,10,10,12,12,10,10,10]`.

**Strings.** `STR#` 146 in `UIText.iff` is read by index:
- 0 and 1 are the origin and the margins, `(x;y)` points;
- 2 is the button caption;
- 3 is the title;
- 4 and 5 are the column heads;
- 6 to 29 are label and tooltip pairs for rows 2, 3, 4, 6–13 and 15;
- 30 to 35 are the format and tooltip pairs for the funds (row 17), days (row 19) and net worth (row 18) lines. Each format has one `%s`.

A missing string falls back to US English, then to empty. A missing caption reads "OK".

**Figures.**
- **Categories.** Rows 3, 4, 7, 8, 9, 11, 12 and 13 show budget categories 1, 2, 4, 3, 5, 6, 7 and 0. Row 15 is their sum.
- **Columns.** The first column is the sum of the last three budget days, `days[0] + days[1] + days[2]`, wrapping. The second is today, `days[0]`.
- **Negation.** The column setters negate each value before formatting it as currency, so spending shows below zero and is drawn in red, `[0x6f2aac]`.
- **Funds.** The funds line reads `0x46d8c9`: 999999 when global 32 is 1, otherwise `budget.funds`.
- **Days.** The days line shows global 28.
- **Net worth.** The net worth line is the funds plus the lot's total value, using the `architecture value multiplier` constant (default 0.7), which is now in `Tuning::architecture`.
- **Lot values.** The original reads the values its lot statistics last stored. They are stored on going back to live mode (`0x416534`), and by Init itself (`0x416558`) when global 19 is not 0, so they always count what was just bought or sold. The simulation does not store them on going to live mode, so the dialog works the objects' value out from the lot when it opens (`Hud::lot_values`, `house::Values::read`) and stores nothing.

**Measure and draw.**
- **Row width.** A row's width is its widest label plus 12 for each indent step, plus its widest columns, plus 120. Centred rows count 0.
- **Row height.** Rows stack from the origin, one line of their font high.
- **Dialog size.** The dialog's width is row 3's right edge plus the right margin. Its height is row 19's bottom plus the bottom margin.
- **Button.** The OK button is one cell of bitmap 4966, 217 by 52. It is centred in x and centred in the bottom margin in y.
- **Text positions.** Labels start 30 in. The columns start 60 and 90 past the widest label and the widest first column.
- **Background.** The background is the 3008 nine-slice.

**Closing.** Escape and Enter (`0x502cc6`) close it, and so does a click of OK (`0x502c8f`). A press outside does nothing.

## Decision 3: the event owner's icon is drawn and takes presses; its actions are deferred

`cTutorialIcon` is constructed by `0x4ff69f` (vtable `0x669c90`) and kept at `[view+0x11ac]`.

- **Placement.** It is a 45 by 45 child of the lot view, placed with its top-right corner at `(view.right - 1, view.top + 1)`, which at 800 wide is `(754, 1)–(799, 46)`.
- **Refresh.** Its refresh (`0x4ffd1d`) runs on signal 0x107 (raised by set-event-owner `0x444bc8`) and on 0xf6 (house load). It hides the icon when there is no lot or no event owner. Otherwise it shows the icon, reloads `BMP_` 300 from the owner's own object file and puts it back home.
- **Drawing.** It draws cell (0, 0) of that bitmap opaque, with no colour key. Without a bitmap it draws three nested one-pixel frames: black, white, black, unfilled.
- **Grid.** Rows start at 6 and columns at 1. A side of exactly 45 sets that count to 1, and the counts are never set back.
- **Input.** Both mouse handlers return 1.
- **Anchored dialogs.** An anchored dialog (caller == event owner) takes the icon's place while it is up: `0x436d71` hides the dialog and shows the icon, and the per-frame tick zooms an outline out to the dialog, then hides the icon. When the dialog is answered (`0x4370fb`), the outline zooms back home.

The port:

- draws the icon over what the lot view drew (the lot, and the pie menu's shade and head) and under the panel and dialogs, while `World::event_owner != 0` and no anchored dialog is shown. It is drawn after the frame's dialog is read, so the frame an anchored dialog shows on already hides the icon;
- reloads the bitmap when the owner's ID or type changes, which covers both signals: a new owner, or a new lot;
- keeps the grid for the game's life;
- swallows presses on the icon before they reach the lot, and starts no right-button camera drag on it;
- tests presses against where the last frame drew it, so a press goes by what is on the screen. The rectangle is forgotten when the lot is replaced or a co-op snapshot is restored;
- gives a press to an open pie menu or a dialog that holds the lot first. The original runs those in `DoModal` (`0x4f6b95`), so the icon gets nothing while one is up, and a press on it closes a pie menu as any press outside its entries does;
- adds its rectangle to the cached-lot restore rectangles, so a hidden icon leaves nothing behind;
- leaves the icon out of camera photos.

The icon is shown only while an event owner exists. All 28 ratchet scenes run with full-frame hash pins and stay unchanged.

## Residuals

- **Budget lot statistics.** Init's `0x416558` stores the lot statistics when global 19 is not 0. The dialog writes nothing to the world, so this is not done (Decision 2 works the values out instead).
- **Budget architecture value.** The architecture's value is the one the simulation keeps: its wall, floor and pool prices are not loaded for the dialog. A wall or floor built since the simulation last stored it is not counted.
- **Budget values in live mode.** In live mode the original shows the values stored on the last return to live mode or day's turn. The port works the objects' value out on opening, so an object that broke since then counts at half at once.
- **Timed prompts behind the Budget.** A non-modal prompt's wall-clock timer runs on while the dialog is open, as it does behind Help Topics, so it can answer itself.
- **Budget tooltips.** The rows' tooltips are not shown.
- **Budget days.** Missing budget days read as 0.
- **Open-pack strings.** The open pack has no `STR#` 146, so its labels are empty and its caption is "OK".
- **Budget opening.** The dialog opens on the press, not the click (Decision 1).
- **Budget in co-op.** The dialog is not available in co-op (Decision 1). Showing it there needs a non-holding variant.
- **Icon press.** The original runs the owner's tree named for showing its situation (`0x444c73` → `0x452bed`), synchronously on the owner's thread. That needs a synchronous tree run in `sims-vm` that can ask dialogs, and a co-op command, which would change `PROTOCOL_VERSION`. A press is swallowed and does nothing.
- **Icon zoom.** The outline zoom (states 1–6, linear on the wall clock) is not drawn, and its duration is in a protection trap at `0x4ffabc`. Anchored dialogs appear and close at once, and the icon hides while one is shown.
- **Icon hover.** Moving the pointer over the icon still updates the lot's hover. The original's icon takes the moves, with cursor-map entry 0.
- **Icon bitmap language.** The bitmap is read as chunk 300. The original's loader `0x4dece6` picks a language's bitmap, and only US English is read.
- **Anchored dialog placement (not changed).** The original anchors a dialog to the icon's rect, or the last dialog's: for the icon, `(W - 1 - w, 1)`. The port puts it at `(W - w, 0)`.
- **Non-modal dismiss box (not changed).** Non-anchored non-modal dialogs use graphic 30, while the port uses 31 for all of them.

Both change how simulation dialogs are drawn, so they are left for their own change, which checks the ratchet scenes that show such dialogs.
