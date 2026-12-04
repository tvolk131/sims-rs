# `sims-ui`: Stale Hover and Press Hygiene, and Two Balloon Residuals

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:** `crates/sims-ui/` only.
  - Hover and press: `family_bin.rs`, `shop{,/draw,/input,/state}.rs`, `saves.rs`,
    `coop.rs`, `neighborhood.rs`, `camera.rs`, `caf/controller.rs`,
    `album/{drawing,state}.rs`.
  - Balloons: `hud/layout.rs` (the personality balloon's picture, with the docs of
    `balloon/draw.rs` to match) and `options/widgets.rs` (the Options help balloon's wrap and
    height).
  - `art.rs` gains a `#[cfg(test)]` `Art::remove`.
  - Tests: unit tests in `camera.rs`, `hud/tests/balloons.rs` and `options/tests.rs`,
    and integration tests in `tests/integration/{family_bin,shop,saves,coop,neighborhood,caf,album}.rs`.
- **Track:** Track B, `sims-ui` polish.
- **Builds on:** #802 (`20261204-sims-game-wave17-portrait-cells-held-bones-wall-sale.md`), which
  listed the Family Bin's hover after a resize as a residual. Also builds on the 1.91 parity ADRs of
  #766, #768, #775, #793 and #795.
- **Public API:** additive only. There are four new public methods: `FamilyBin::relayout`, and
  `clear_hover` on `CafController`, `PhotoAlbumDialog` and `SaveManagerDialog`. Nothing in
  `sims-game` has to call any of them. Every existing signature is unchanged, so `sims-game`
  builds as it is.
- **Not touched:** every other crate, `docs/roadmap.md`, `docs/legacy-mining-audit.md`.
  `Saved::FORMAT` stays 18, `PROTOCOL_VERSION` 12, `ALBUM_FORMAT` 2, and
  `crates/sims-game/tests/ratchet.txt` is unchanged. The 48 binary-verified `native_tables`, the
  448 `BuyAvailability` bytes and the `geometry.rs` bevel and overlap sweep stay green.

## 1. The resize residual: the host already re-hovers

#802 recorded that the Family Bin's hover goes stale when the window changes size. Reading
the host shows that it does not, through the game. After every resize, `App::sync_size`
(`crates/sims-game/src/app/shell.rs`) calls `session.hover(point)` whenever the pointer is in
the window and no drag is held. That call reaches the active screen's `hover`, the Family Bin's
included. So the hover is measured again in the new layout.

The widget on its own still kept a hover measured for the old frame until the next event.
That is a trap for any other host, and for a draw that comes before the host's re-hover.
`FamilyBin` now keeps the pointer's position and the frame size its hover was measured in:

- `draw` measures the hover again at that position when the frame it draws into has another
  size, unless a thumb drag is held. It draws, and hits, the list at the offset clamped to the
  new frame's rows, as `sync` clamps it before the next press. So a list scrolled to the bottom
  of a short window shows in a taller one the rows a press there acts on.
- `press`, `release` and `double_click` re-hover at their own point first when the frame size
  changed, so the press acts on what is drawn under the pointer.
- `relayout(frame_size, view)` is new and public. It measures the hover again (or clears it with
  no pointer on the window), and returns whether the hover changed. A host that keys the members'
  portraits on `hovered_member` can use it. The draw does not need it.
- `clear_pointer` forgets the position.
- The release that ends a thumb drag hovers what is under the pointer. The drag's moves scroll
  the list and hover nothing, so without it a pointer released over a row left it unlit until
  the next move.

This part is defensive. The tests compare the bin's pixels after a resize with a fresh bin
hovered at the same point in the new size, for a member, a button with its tooltip, and a press.
Two more cover the clamped offset and the release after a thumb drag. Another has `relayout` report
a hover that a shrunk list moved, which needs the hover taken before `sync` clamps the list.

## 2. Stale hover and press: the sweep

Every interactive widget was checked for a hover or a press that outlives a resize, a scroll,
a key, a tab or screen switch, or a `sync`. The real bugs below are fixed. Each fix has a test
that fails with the fix taken out (checked by reverting each fix in turn).

| Widget | Bug | Fix |
|---|---|---|
| Family Bin | The mouse wheel (`scroll`, and `sync` when the list shrinks) kept the hovered row's index. The highlight followed that family off the slot under the still pointer, or out of view. | `set_scroll_offset` moves the row hover by slot: the family now in the same slot is hovered, or none past the last family. The member hover is dropped, because that row now holds another family's buttons. |
| Shop picker | `scroll`, and a keyboard selection the list follows, left `ItemCard(n)` hovered. The highlight stayed on item *n* wherever it went, not on the card under the pointer. `scroll` also compared its new offset with the stored one rather than the one on show, so a wheel after a followed selection could move the list and report no change. | The pointer's position is kept (and cleared on `open`, `close`, `clear_hover`). The draw lights the card under it in the layout it draws. `scroll` moves from the offset on show, always stores the result, and reports whether the list moved. `pointer_move_changed` compares what the draw lights (that card, and the other controls by the stored hover), not the hover the last pointer event measured. So a move onto a button the preview pane slid under the pointer still redraws. `clear_hover` reports a change when it forgets a kept pointer, since the draw may light a card under it. |
| Save manager | The same bugs with `SlotRow(n)` on `scroll` and `select_prev`/`select_next`. | The same fix, and a new `clear_hover` for a host's leave. It reports a change when it forgets a kept pointer: a refreshed list can put a row under a pointer that hit nothing. |
| Co-op lobby | `set_tab` (the Tab key) kept a hover on a control of the other tab. The Join tab's buttons are narrower and placed elsewhere, so a stale primary hover lit a button the pointer was not on. | Only the tab buttons' and Close's hovers stay, since they do not move. The next pointer move hovers what the new tab has under the pointer. |
| Neighborhood bar | A press dragged off its button still drew the pressed cell. | `held(button)`: pressed *and* hovered, as for every 1.91 button (`0x5e46a2` → `0x5e475c` → `0x5e480a(0)`). The release already decided by where it lands. |
| Camera strip | The same as the neighborhood bar. | The same `held`. |
| Create-a-Family / Create-a-Sim | A click that changes screens (Add, Edit, Done, Cancel) left the old screen's control hovered, so its tooltip showed over the new screen until the pointer moved. | `tooltip()` answers only for a control of the screen on show. `hovered()` is unchanged, because `sims-game` reads it for click sounds. New `clear_hover()` drops the hover and keeps any press or drag, for a host's leave. |
| Photo album | A key that changes the photo, or opens the delete question, left a hover keyed on the old photo's id or on a control now covered. `close` kept the pointer, so a reopened album hovered the old point. | `draw` (already `&mut`) re-hits the hover at the kept pointer in the layout it draws. `open` and `close` forget the pointer, and a new `clear_hover` does too, for a host's leave. |

Checked and found sound: the travel bar and travel dialog, Phone Book, credits roll, co-op HUD
overlay, dialogs, pie menu, the live HUD and its strips, Options, needs history, book, queue,
cheat console, Help, budget, bio editor, buy, build, dispose, household, balloons, house,
tutorial and its icon, overhead, picture-in-picture, loading and thumbnail.

## 3. Two 1.91 balloon residuals

### The personality balloon's picture is the portrait cell

Pressing a personality row's label opens a balloon with the person's picture. The port showed
the bare face (`Faces::face`, cut by `crop_face`). 1.91 calls `0x4e92a8` (from `0x5216fb`).
That routine:

- hands back the entry's cached atlas at `+0x14`;
- if there is none, builds it. It loads the `BMP_` 2002 face (`0x4e9338`), and `0x4e7082` lays
  it into the portrait template (`0x4e936f`), which is then stored (`0x4e937e`);
- returns nothing when the template is missing (`0x4e9360`).

The caller then shows the atlas's `(0, 0, 45, 45)` (`0x521707..0x52172a`), which is cell 0, the
template around the face. #775's ADR reads `0x4e92a8` the same way. `fit` now takes
`Faces::portrait(art, guid, 0)`, the same cell the HUD portraits and the queue already draw.
Without the template there is no picture, as there is without the face.

### The Options help balloon follows the shared balloon rule

Options fills the shared balloon `[esi+0x198]` (`0x5106bc` title, `0x5106ea` body, `0x5103fe(0,
pic)` the picture in the left slot) and shows it through `0x50fa95` (`0x51675f..0x51679a`). That
is the same layout as every live panel balloon (`0x50fc30`, ported as `balloon::lay_out`):

- the body is broken by the font's own line fit to `535 − text left`, which is 530, or 367 beside
  a picture;
- the height is the title's line plus the body's lines plus 24, at least 127;
- the body starts on the line after the title, with no extra gap.

The port wrapped words at 520 and 357 with `Font::wrap`, and added 4 below the title in both the
height and the draw. `layout_balloon` and `draw_balloon` now follow the shared rule. The test
lays the same help text out both ways, with and without a picture, and requires equal lines,
rect and text left. It also draws the balloon with title and body line heights unlike each
other, and checks the height and where each drawn line starts. A window narrower than the 559-wide balloon still narrows it, and the text
with it, by the width the balloon loses. That is the port's own handling, since 1.91 never runs
below 800 wide. #793 listed this wrap as needing a capture. The disassembly settles it, because
the routine is the one the HUD's balloons already match.

No ratchet scene or oracle shot opens either balloon, so no pixel baseline moves.

## 4. Left as they are

- **Other controls lighting while a press is held elsewhere.** Some dialog, bio editor, Help,
  book and HUD buttons draw their hover look while another control holds the press. Whether
  1.91 captures the hover there depends on the window class, and the evidence read so far is
  not conclusive. Unchanged.
- **The neighborhood bar's hover capture.** While the bar holds a press, the host still sends
  its moves to the lot map (`crates/sims-game/src/neighborhood/pointer.rs`), so lots can hover
  during the drag. Changing that is a host change.
- **The Gifts page.** `clamp_pages` writes back the relationships and interests pages, but not
  the gifts (inventory) page. That is right. 1.91 only reads `[esi+0x450]` in the gifts layout
  (`0x51e355`) and clamps a local copy, which `gifts()` already does.
- **Leaving the window with a modal open.** The shell's `leave` returns early while the save
  manager, album, lobby or another modal is open, so their hover stays where the pointer left.
  That was so before this change: the album's draw now re-hits at the kept pointer, which is the
  same spot. The album and the save manager now have `clear_hover`, which forgets the pointer as
  well as the hover, but only the host can call it. The kept pointers are also cleared on `open`
  and `close`.
- **A portrait strip narrower than 3 pixels** (#775) and **language `0x13`'s 530 balloon edge**
  are closable here, but no install has such a strip, and the host's language is fixed. Left
  for completeness work.

### Host hooks for `sims-game`

None of these is needed for the fixes above. Each closes the rest of a gap:

1. Re-hover at the current pointer after a screen switch (`switch_kind`, `close_family_bin`, and
   modal closes), as `sync_size` already does after a resize. That would light the control under
   a still pointer at once, rather than on its next move.
2. Call the new `CafController::clear_hover` from the shell's `leave`. Today `leave` returns
   `false` for the Create-a-Family screen and leaves its hover, and the hover's tooltip, up. Call
   the new `PhotoAlbumDialog::clear_hover` and `SaveManagerDialog::clear_hover` there too,
   before its early return for an open modal.
3. Have `toggle_coop_lobby` clear the neighborhood bar's press, so opening the lobby from the bar
   cannot leave the bar holding it.
4. Optionally call `FamilyBin::relayout` from `sync_size`, beside the re-hover it already does.

## What would reopen this

- A capture showing a 1.91 control drawn pressed with the pointer off it. That would reopen
  `held`.
- A capture of the Options or personality balloon that differs from the shared layout.
- A host that draws widgets without calling their pointer methods. Such a host would need the
  draw-time re-hits extended to the remaining hover-only widgets.
