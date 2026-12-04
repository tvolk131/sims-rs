# The Wall press's upper-floor support, the `sims-ui` host hooks and the destination picker's notice in `sims-game`

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only.
- **Follows:** the `sims-game` Wave 19 hook of
  [the Wall upper support and sell slot tree entry](20261210-sims-vm-wall-upper-support-and-sell-slot-tree.md)
  (#808), the host hooks of
  [the stale hover and press hygiene entry](20261204-sims-ui-stale-hover-press-hygiene-and-balloon-residuals.md)
  (#807, "Host hooks for `sims-game`"), and the message box stand-in kept by
  [the Wave 18 entry](20261204-sims-game-wave18-lot-splice-body-scales-map-escape-picker-lots.md)
  (§d, "Kept, as the stand-in for the message box").

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` stays 12 and `ALBUM_FORMAT`
stays 2. The ratchet's 28 scenes are byte-identical and `ratchet.txt` is
unchanged.

All addresses are from the 1.91 image, read at base 0x400000. This is
disassembly only, with no new live capture.

## (a) The Wall press asks the corner upstairs

`press_build`'s Wall branch (`crates/sims-game/src/game/build_mode.rs`)
now asks `Lot::wall_press(corner, level, demolish)` before it starts a
drag, as #808's hook describes (`0x48b1d3..0x48b22d`, `0x48b055..0x48b146`):

| `sims_vm::WallPress` | What the press does |
| --- | --- |
| `Drag` | Starts the drag as before. |
| `Unsupported` | Plays the tool's limited error (`UI_error`) and starts nothing. |
| `Ignored` | Nothing: no sound and no drag (a locked tile). |

`demolish` is true only for the Control-only mode (1.91's mode 1,
`0x48b65b`). The co-op press goes through the same branch, but asks
`sims_vm::wall_press_at` in rotation 0 and without Move Objects. Co-op
peers plan their wall edits in rotation 0 (the preview passes 0 too), so
a press checked in the host's view rotation could refuse a drag every
peer would accept.

**The press sound for Shift+Control.** 1.91 plays the press sound unless
the mode is 1 (`0x48b1a4..0x48b1cc`). Shift+Control is mode 2
(`WallDragMode::RoomBoxDemolish`), so it now plays the press sound too.
Before, only the plain and Shift presses did.

Tests: `the_wall_press_asks_the_corner_upstairs_and_mode_2_clicks` and
`the_coop_wall_press_asks_the_corner_upstairs`
(`crates/sims-game/src/game/tests/ui_sounds.rs`) give an upper-floor corner
support or take it away through the floor array, and check each answer
with its sound for modes 0, 1 and 2. They check a locked tile too, and in
co-op a locked tile that only rotation 0 makes the corner's own, with the
lot's view rotation at 2. A point is projected at the level it is pressed
on, because the camera level changes the unprojection.

## (b) The four `sims-ui` host hooks of #807

1. **Re-hover after a switch.** The shell has a new `pointer_layer()`: the
   screen, the map kind, and a bit for each modal that can be open (save
   manager, album, travel dialog, co-op lobby, import picker, credits,
   dialog). The window (`App::rehover_after_switch`,
   `crates/sims-game/src/app/shell.rs`) compares it once a tick, right
   after it drains the shell's audio. When the layer changed, it hovers
   again at the kept pointer (`NeighborhoodShell::rehover`). This works
   like `sync_size` after a resize, and like that re-hover it waits while
   a camera drag is held. The change is not recorded while it waits, so
   the first tick after the drag ends hovers.
2. **The shell's `leave`.** It now calls `clear_hover` on the save
   manager, the photo album and the co-op lobby before its early return
   for an open modal. For Create-a-Family it returns
   `CafController::clear_hover`, so the hover and its tooltip go.
3. **The lobby takes the bar's press.** `toggle_coop_lobby`'s open branch
   and `open_coop_lobby` call a new `release_bar_pointer`. That clears the
   bar's hover and press, the travel chrome's capture and any pressed lot.
4. **The Family Bin's layout on resize.** The shell's `resize` calls
   `FamilyBin::relayout` with the bin's view when the size changes on the
   Family Bin screen.

Tests: `crates/sims-game/src/neighborhood/tests/host_hooks.rs` covers the
shell side of each hook. `crates/sims-game/src/app/tests/rehover.rs` covers
the window's per-tick check: a map switch, a modal closing, the Family Bin
closing, a held drag, and the pointer having left.

## (c) The destination picker's notice

### What 1.91 does

Each map's lot callback ends the picker's modal loop only for a lot the
trip can go to. For any other lot it may open a message box over the map
and leave the picker running under it:

- **The main map (`Dialog` kind 8, `0x558f6c`).** A community lot posts
  `0x10`. A residential lot (zoning 1) calls `[0x6f2a58]+0x48`'s `+0x2c`
  (`0x4f6956`) with the body, the title and two zeros. The map screen fills
  both strings at `0x55be62..0x55bee1` into `[0x6f57f8]` from
  `GameData/UIText.iff` `STR# 260`: string 0 is the title and string 1 the
  body. Any other zoning does nothing.
- **Magic Town (`Dialog` kind 13, `0x556305`).** Lots 90 to 92 call the
  same function with `0x6f5514` (body) and `0x6f5508` (title). Those are
  filled at `0x554a94..0x554b0b` from `STR# 261`'s strings 1 and 0. The
  load needs at least two strings. Lots 93 to 98 post `0x10`.

In the US English install, both tables share one short title. `STR# 260`'s
body says that a residential lot cannot be visited and asks the player to
choose again. `STR# 261`'s body says that the lot is a private one and
asks the player to choose one of the town's other lots.

`0x4f6956` builds the message box `0x5e5271` (vtable `0x6741a4`) with one
OK button and runs it in `DoModal` (`0x5dab4b`). That is the same function
behind the port's `Hud::open_notice_dialog` (the `v` key's notice,
`0x4d104b`). So the box sits inside the picker's modal loop: it is drawn
above the map, it takes every input until OK, and the map comes back as
it was.

**Opening is silent.** Nothing calls the interface sound function
(`0x57a54c`) within two calls of `0x4f6956`, the box's constructor,
`0x5e58ee`, `0x5de0d0`, `DoModal` or any of the box's vtable methods.

### What the port does

- `DestinationMapPicker::release` (`crates/sims-game/src/destination_picker.rs`)
  answers a lot the trip cannot go to with
  `DestinationPickerAction::Refused(LotRefusal)`:
  - `ResidentialLot` on the main map's picker (`OldTownLotPicker`) when
    the catalog says zoning 1;
  - `MagicTownLot` for lots 90 to 92 on Magic Town's.

  Any other lot on the main map now gives a silent `Redraw`. `InvalidLot`
  (`UI_error`) stays only for a lot on another picker that the catalog
  does not let the trip go to: one missing from the save's catalog, such
  as a Magic Town lot from 93 to 98. That is a port-only case, because
  1.91's lists come from the map itself.
- The game opens the notice (`Game::open_picker_notice`,
  `crates/sims-game/src/game/picker_notice.rs`) with `LotRefusal::strings_id`'s
  strings 0 and 1 in US English. They are read from the install's
  `UIText.iff` when the notice opens, and are empty when the table is
  missing. Nothing plays as it opens: the `UI_error` stand-in is gone.
- **Draw order.** Before each frame the game tells the HUD whether a UI
  dialog is up over the picker (`Hud::set_dialog_over_overlay`). While one
  is, the HUD's pass lays the dialog out but does not draw it. The game
  draws the picker, the co-op status overlay, the dialog
  (`Hud::draw_dialog_over`, at the same fade alpha) and then the co-op
  lobby. A simulation dialog with no UI dialog over it is drawn by the
  HUD's own pass, under the picker, as before: it takes no input while the
  picker is open.
- **Input order.** While a notice is up over the picker
  (`Game::picker_notice_open`), press, release, hover, leave, Enter and
  Escape go to the HUD's dialog before the picker and before the co-op
  status buttons, which show no hover under it. The picker sees none of
  them, so it keeps its hover, its press and its state. The release path
  does not drop background captures first, because that would release
  the notice's own button before its release could answer it. OK, Enter
  and Escape each close only the notice, and the picker stays open. When
  the notice opens, its buttons are hovered from the pointer as it is
  then, because the moves before went to the picker. A move or a leave
  under the notice reaches only its buttons (`Hud::hover_dialog`), so
  nothing under the picker sees it: no help balloon is dismissed and
  nothing plays.
- **The co-op lobby over the notice.** The lobby can open over the notice
  (a peer, the menu). It is drawn last and takes presses, releases and
  keys first. A release outside the window ends the lobby's press without
  activating a control, and the notice under it sees nothing.
- **The notice goes with the picker.** The game keeps the refusal's title
  and body (`Game::picker_refusal`). When the picker closes for any reason
  (a co-op peer's answer, a new panel, a restore), a notice still up with
  that text is closed too, with its layout, button capture and fade. In
  1.91 the box cannot outlast the picker's modal loop. A notice of any
  other kind stays. The mark is dropped when a UI dialog is answered and
  when another notice is shown, so a later notice with the same text is
  not taken for the refusal.
- **The OK button's sound.** OK answers through the HUD's shared
  UI-dialog path, which plays `UI_click` when the answer is taken. That is
  unchanged here. The map screens set their buttons' default press sound
  to `UI_Nhood_click`, so the box's OK on a map may click with that sound
  in 1.91. That is not confirmed, and is left for a capture.

### Tests

`playtest_regressions::magic_hole_and_downtown_pickers_use_real_graphical_destination_maps_end_to_end`
(Magic Town, lot 90) and the new
`playtest_regressions::the_main_map_picker_opens_its_notice_for_a_residential_lot`
(the main map, the residential lot 5, through `preview_special_panel`)
share `check_picker_notice`. It checks that:

- the lot clicks at the press, and the notice opens silently with the
  install's `STR#` strings while the picker stays open;
- with the notice open, 90% of the pixels in its rect differ from the
  frame after it closes, and 99% of the pixels around it match, so the
  notice is drawn above the picker;
- a press and release on the map under the notice reach the notice and
  not the picker;
- the picker takes no move while the notice is up, so a lot the trip can
  go to does not light;
- the OK button, Enter and Escape each close the notice and leave the
  picker open. For Enter and Escape the picker has such a lot hovered, so
  a key that reached the picker too would choose it or cancel the picker.

`crates/sims-game/src/game/tests/picker_notice.rs` checks that the notice
closes with the picker and that an unrelated notice stays, even one with
the refusal's text. It also checks that the draw flag is set only while a
notice is up, that the notice hovers from the pointer it opens under, that
the pointer under it leaves a help balloon and plays nothing, and that a
release outside ends a lobby press over it.

The main map's silent case (a zoning other than 1 or 2) is not covered by
a test: the main map in the installs at hand shows no such lot.

## (d) The body scale test checks which world each load brought back

`wave1_integration::save_slots_restore_bodies_at_the_natural_scale` now
gives each saved world its own tick count. The manual slot holds 11,111.
The lot is moved on to 22,222 before the slot is loaded, so the load has
to bring back 11,111. The lot then runs three ticks and is saved, and is
moved on again before F9, so F9 has to bring back the saved count. Before
this, the test checked only that the bodies came back at the identity
scale, which it would also have seen had the wrong world loaded.

## What would reopen this

- A capture of the OK button's press sound on a map's message box.
- A main-map lot whose zoning is neither 1 nor 2. It should do nothing.
- A capture of the box's position over the map, if it differs from the
  shared notice layout.
