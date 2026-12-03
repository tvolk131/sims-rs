# Build Mode arms build list objects from their list; the hover's bit 4 is Control's; a dialog under a closed modal is hit at once

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only.
- **Closes:**
  - two of the "Caller hooks" of
    `20261203-sims-vm-build-classification-and-hover-flags.md`: Build
    Mode's arming, and the hover doc's key;
  - the "A dialog shown between draws" residual of
    `20261203-ui-balloon-hover-and-catalog-right-press.md`, for a
    non-modal dialog left under a closing UI dialog.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. The co-op wire
is unchanged (see (a)). The ratchet's 28 scenes are byte-identical and
`ratchet.txt` is unchanged.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

| Item | 1.91 | Port before | Result |
| --- | --- | --- | --- |
| An object chosen from a Build Mode list, put down | armed with `+0x76` set (`0x4878f3`), so armed again (`0x486806..0x48684c`) | armed as a Buy catalog row: armed again only with Shift held or word 96 == 1 | **Ported**: armed from its list, it repeats |
| The same object chosen from the Buy catalog | `+0x76` from word 96 only | the same | unchanged |
| The key for the hover's bit 4 (`0x10`) | Control (`0x485a43`), in the door/window drag | doc said Shift | **Doc fixed**; no code change |
| A non-modal dialog under a UI modal that closes | its widget is still up, so a press hits it | laid out again only at the next draw | **Ported**: laid out at once |

## (a) Build Mode arms from its list

`0x4878f3` sets the tool's class from where the object was chosen: a
Build Mode list (`0x487ab6`, mode `3 + list`) or the Buy catalog
(`0x43ac3a`, mode 2). An object armed from a list always has `+0x76`
set, which `0x486806..0x48684c` reads after it is put down to arm the
same object again, whatever its word 96 says. #747 gave `sims-vm` that
rule as `Lot::buy_start_from(guid, level, direction, source)`.

`Game::catalog_source` is the source for the object in hand:
`CatalogSource::Build` in Build Mode, else `CatalogSource::Buy`.
`Game::set_mode` disarms the tool, so the mode an object is put down in
is the mode it was chosen in. Both places that arm the tool use it:

- `hover_buy`, the first arming when the pointer reaches the house;
- `commit_buy`'s re-arm after a placement, for `keep_buying`.

An object armed in Build Mode that is in no build list is classified as
a Buy catalog row (`Lot::arm_class`), as before. Buy Mode is unchanged.

**Co-op.** `coop/buy_build.rs` keeps `buy_start` (Buy). Sending the
source would add a field to the wire and need a `PROTOCOL_VERSION` bump,
which this record does not make. A co-op placement is sent as a command
and re-armed by `sims-game` itself, which keeps the selection only while
Shift is held (`coop_shell.rs`); `keep_buying` is not consulted there. So
a co-op purchase repeats only with Shift held, from either catalog, as
before. That is a residual, below.

## (b) The hover's bit 4 is Control's

The buy tool's hover (`0x485a2e` → `0x486d95`) sets bit 0 of `+0x114` on
the object in hand, or with nothing in hand on the object under the
pointer. Its other mark, bit 4 (`0x10`), comes from `0x485ae7` →
`0x485b08`. That is the door/window drag: Control held (`VK_CONTROL`,
read at `0x485a43`; the Shift read at `0x485a3f` is discarded) in modes
3 and 4 with `+0x77` set, which sets `+0x79` (`0x485a7c`). The mark goes
on the wall object `0x4a68a5` finds, not on the object pointed at.

`sims-game`'s `Game::pointed` doc said a "shift-pick" (`0x485a8b`) set
`0x10`. It now names Control and says where the mark lands. The drag
(`+0x79`) is not ported, and the port's hover models bit 0 only. So
neither modifier changes what is pointed at, and no hover code changes.
The `ctrl_held` field doc now notes that 1.91's buy tool also reads
Control for that drag.

## (c) A non-modal dialog under a closed UI modal

While a UI modal (`ui_dialog`) is up, a simulation dialog shown or
already up waits behind it. When the modal closed, the port cleared
`Hud::dialog` and laid the simulation dialog out at the next draw. A
press before that draw missed a non-modal dialog's rect and dismiss box
and went to the lot.

`Hud::reshow_covered_message` now does what both close sites
(`take_ui_dialog_answer` and `close_special_book_dialog`) did, plus one
thing. A non-modal dialog is laid out at once at `dialog_view_size`, as
#745's `Hud::show_message` lays out a non-modal dialog that replaces one
on screen. A modal one is still laid out only when drawn, so no press
reaches it before it is seen. `Hud::forget` (restore) still clears both,
as before.

`dialog_view_size` was set only by a draw and by a resize. The HUD's own
modals (`open_options_dialog`, `open_notice_dialog` and
`open_special_book_dialog`) are laid out at the size they are given, and
now record it too. So a modal opened and closed before the first draw
still leaves a size to lay the dialog under it out at.

`Hud::show_message` laid a new non-modal dialog out at once when one was
laid out, but left the old layout in place for a new modal one, until
its draw. That predates this record, but uncovering a non-modal dialog
now gives it one more way in. A press on the old dismiss box could then
answer the unseen modal. A new dialog that is not laid out at once now
drops the old layout, so a modal one takes no press before it is drawn.
`show_message` runs only for a dialog not already shown (a re-read of
the same dialog updates it in place), so a modal on screen keeps its
layout.

## Tests

All install-free (`SIMS_INSTALL` unset):

- `edits_and_catalog::a_build_list_object_repeats_after_placement_from_build_mode_but_not_from_buy_mode`.
  The open pack has no build list objects, so the test stages it and
  adds one clean-room definition (`open_build_list_object.iff`): build
  type word 69 = 7, room word 39 = 0, word 96 = 0, GUID `0x7F00_0F01`,
  whose main tree idles, and a tree table id so the Build catalog lists
  it. It is chosen from the Build catalog (`select_build_item`), put
  down, and
  must be armed again (`keep_buying`, a new held object). Armed and put
  down in Buy Mode, it must not be.
  - With `CatalogSource::Buy` at both call sites, the test fails.
- `edits_and_catalog::modifier_keys_do_not_change_the_buy_tools_pointed_object`.
  In Buy Mode with nothing in hand, and in Build Mode with the build list
  object in hand, `Game::pointed` is the same for each of the four
  Control/Shift combinations.
- `panel_presses::a_non_modal_dialog_under_a_closed_modal_is_hit_before_the_next_draw`.
  A notice opened over a non-modal dialog and answered leaves the
  dialog's layout as drawn before the next draw. Its dismiss box takes a
  right press. A modal dialog under the notice is not laid out until
  drawn.
  - With the non-modal layout left to the draw, the test fails.
- `panel_presses::a_modal_dialog_replacing_a_laid_out_non_modal_one_takes_no_press_before_it_is_drawn`.
  A modal dialog shown in place of the uncovered non-modal one has no
  layout before its draw, and a press and release on the old dismiss box
  leave it unanswered.
  - With the old layout kept, the test fails.

`Game::open_staged_open_pack` is `Game::open_open_pack` on an already
staged pack, so a test can add clean-room files to the staged install
first. `open_open_pack` stages and then calls it.

## Residuals

- **Co-op Build-list arming.** See (a). It needs the source on the wire,
  which means a `PROTOCOL_VERSION` bump.
- **Keys before the first draw.** The dialog keys (`confirm_key`) read
  the active message, not its layout. So Enter or Escape can answer a
  modal simulation dialog shown, or uncovered, since the last draw. That
  predates this record and is not changed by it: (c) is about presses.
- **The door/window drag (`+0x79`) and its bit 4 mark.** Unchanged from
  `20261203-sims-vm-build-classification-and-hover-flags.md`.
