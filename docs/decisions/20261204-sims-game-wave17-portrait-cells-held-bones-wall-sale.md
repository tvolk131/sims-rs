# Portrait cells, held bones, the wall object sale and the build presses' refusals in `sims-game`

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only.
- **Follows:** the `sims-game` hooks in
  [the portrait atlas and destination picker entry](20261204-sims-ui-portrait-atlas-dest-picker-and-residuals.md)
  (§1, §2) and
  [the held bones and wall object sale entry](20261204-sims-people-held-bones-and-sims-vm-wall-object-sale.md)
  (§1.6, §2.6), and the residuals of
  [the Wave 16 entry](20261204-sims-game-wave16-grab-offset-dest-keys-export-build-sounds.md).
- **Corrects:** §2.1 and §2.6 of
  [the held bones and wall object sale entry](20261204-sims-people-held-bones-and-sims-vm-wall-object-sale.md):
  the sale happens on the release, not the press (see (c)).

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` stays 12 and `ALBUM_FORMAT`
stays 2. The co-op wire is unchanged: the co-op sale uses the existing
`BuyBuildEdit::SellObject`. The ratchet's 28 scenes are byte-identical and
`ratchet.txt` is unchanged.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

## (a) Portrait atlas cells in the phone book and the family bin

- **The phone book.** Each entry's portrait is the atlas's top-left cell,
  `Faces::portrait(art, guid, 0)` (`0x5231d7` stores the neighbor's
  atlas; the draw takes `(0, 0, 45, 45)` at `0x522a5b`), where it was the
  bare face. Without the atlas's art it falls back to the bare face, as
  the family bin does. When the dialog opens for a caller, `set_caller_portrait`
  gets the caller's cell 0 (`Init`, `0x523275`), which the dialog shows
  while the caller knows no one.
- **The family bin.** Each member's portrait is
  `faces.portrait(art, guid, member_cell::NORMAL)`, falling back to the
  bare face when the person has no atlas. Before each Family Bin draw,
  `NeighborhoodShell::sync_family_bin_portraits` compares
  `FamilyBin::hovered_member()` with the member it drew last. It gives the
  newly hovered member cell 2 (`member_cell`, `0x543287`) and puts the one
  it left back to cell 0. Only those two entries are rebuilt.
- **Boundary: the hand cursor.** 1.91 shows the hand cursor over a member
  (`0x542cbc`, cursor `0x1a`). `sims-game` never sets the system cursor's
  shape for any control, so this is left with the rest of the cursor
  work. What a click on a member does was not read.

Tests: `game::tests::dialogs::the_phonebook_shows_portrait_atlas_cells`
and, with an install,
`neighborhood::tests::family_bin::the_family_bin_shows_atlas_cells_and_the_hovered_member_cell_two`.

## (b) Held bones

- `Session::render`, the window's draw, calls `game.set_hold_bones(true)`
  before it draws, for every game it shows. People's skins then keep
  bones that no current animation layer drives, from frame to frame, as
  1.91's skins do. The hook sits there rather than in the redraw loop so
  that a test can reach it without a window
  (`app::tests::the_window_holds_the_skins_bones`).
- The ratchet harness never goes through `Session`, so holding stays off
  there, as the earlier entry requires, until the ratchet is re-pinned.
- The pie menu's portrait (`head_in_viewport_pose`) and the speech
  balloon's portrait (`render_speech_portrait`) pose with
  `posed_leaving_held_bones`, so a portrait of someone the house view does
  not draw (on another level, say) does not move their held bones.
  `pie_head` uses the body as loaded and poses nothing, so it is
  unchanged.

**Test sensitivity.** `people::tests::portraits_leave_the_held_bones_alone`
draws the house, a portrait, and the house again, with holding on, and
asserts that the second house frame equals one drawn with no portrait in
between. On every installed house tried, the portrait's sampled bones
match rest, so the test cannot see a portrait that writes held bones. It
stands as the contract, and `sims-people`'s
`a_query_leaving_held_bones_samples_nothing` is the test that can tell.

## (c) Control-click sells a door or window from its wall

### Correction: the sale is on the release

The earlier entry's §2.1 calls `0x48654d..0x4866e2` "the press", and its
§2.6 asks for the sale in `pointer/press.rs`. That range is in the object
tool's **release** handler. In the tool's vtable `0x667cd0`:

| Slot | Handler | Role |
| --- | --- | --- |
| `+0x1c` | `0x485a2e` | the pointer's move |
| `+0x20` | `0x485f98` | the press |
| `+0x2c` | `0x4864d0` | the release |

The Wall tool's press `0x48af6f` sits at `+0x20` of its own vtable
`0x667e78`, which confirms the slot.

### What 1.91 does

The tool reads Control in each handler (`0x485a43`). With it held, while
the tool holds a door or window class (mode 3 or 4, with `+0x77`), it
sets `+0x79`. Then:

1. **The move** (`0x485a8b..0x485b0d`) takes the held object off the lot
   when it is on it (the on-lot test `0x432595`, then its `+0x50(1)`). It
   picks with `0x4a68a5` (2 for a door, 3 for a window) and marks what it
   finds with `0x486d95(found, 1)`: `+0x114 = (old & 0x1e) | 0x10 | 1`. It
   then jumps to `0x485f5f` and returns, so the held object does not
   follow the pointer.
2. **The press** (`0x485f98`) runs the move first. It sets the button
   down (`+0x74 = 1`) and the press point (`+0x5c`, `+0x60`). With the
   gate open it takes the held object off the lot again when it is on it
   (`0x486055..0x486077`), then returns (`0x4862d5` → `0x486cee`). It
   starts no drag and plays no sound.
3. **The release** (`0x4864d0`) runs the move (`0x4864f0`) and reads
   Control again. With the gate open (`0x48654d`) it takes the held object
   off and picks (`0x4865a8`), then calls `0x486d95(found, 0)`. With
   nothing found it goes to the tail (`0x4868ec`). Otherwise it sells,
   plays its sound (`0x486675`), runs `UserPickup` (`0x4866d8`) and
   `0x487df3`, then goes to the tail. The tail runs the move at the
   release point (`0x4868fc`).

**Bit 4.** A byte search of the image found no reader of `+0x114` bit 4
(`0x10`) other than its setter at `0x486dd1`. It draws nothing. So the
port's mark is only "pointed", bit 0, the pointer's light.

### The port

`game/wall_sale.rs`:

- **The gate** (`wall_sale_kind`). Control held in Buy or Build Mode, with
  a door or window picked up from its wall in hand. Offline, the class is
  the cursor's (`Lot::buy_wall_drag`). In co-op, the held object is only a
  preview, so its build list gives the class: 1 for doors, 2 for windows
  (`0x487b33`), and the pick argument is the list plus 2.
- **The move** (`hover_wall_sale`, from `hover_buy`). Offline, it takes
  the held object off the lot when its Tile Cursor stands on the lot's
  inner tiles (`Lot::buy_hide`). That is the cursor `buy_sell_wall_object`
  tests, and a held object that does not fit leaves the Tile Cursor on the
  lot alone. It picks with `Lot::sprite_pick_for` (in co-op,
  `Lot::coop_wall_sale_pick`, which takes the preview off a copy) and
  records the find. `Game::pointed` returns it while the same object is in
  hand. The held object does not move.
- **The panel.** The pick looks at no pixel under the panel or a dialog,
  and the mark lights nothing while the pointer is there. 1.91's lot view
  ends at the panel, so a drag released over it picks nothing. The port's
  canvas runs under the panel, so it needs this guard.
- **The press** (`press_wall_sale`, from both the Buy and the Build press).
  It runs the move at the press point and holds the button down, silently.
  Every native press clears the commit flag `+0x81` (`0x486021`), and this
  one never sets it. It writes the press point (`+0x5c`, `+0x60`), which
  the move's rotation and the grab offset measure from. It does not write
  the release's anchor (`+0x64`, `+0x68`), which only the ordinary press
  writes (`0x486233`). So if Control is let go before the button comes up,
  the release is the ordinary one. It measures its drag from the last
  ordinary press (`0x486700..0x48671e`) and places when the pointer is 2
  pixels or more from there. The port keeps that anchor as
  `Game::buy_anchor`, recorded at each release.
- **The release** (`release_wall_sale`). Offline, it calls
  `Lot::buy_sell_wall_object`, which picks and sells. On a sale it plays
  the object tool's limited `UI_archtool_delete` for a refund of 0
  (`0x492b05`), else `UI_moneyback` (`0x492ad4`). It refreshes the drawn
  world whether or not it sold, since the sale's hide can take the Tile
  Cursor off. It then hovers the release point. It places nothing, and the object stays in hand. In
  co-op, the release sends `BuyBuildEdit::SellObject` for the object the
  pick found. It sends nothing unless the sale's own checks pass: build
  list 1 or 2, and `CanDelete`, as `Interpreter::sell_wall_object` checks
  them. A sale those checks refuse is silent, as the offline one is. As
  with the existing co-op Sell (`buy_mode.rs`), the sound plays when the
  command is sent. If another peer sells the same object first, the batch
  refuses the second command after its sound has played.
- **Control.** Native reads Control only inside its handlers, so pressing
  or letting go of Control does not move anything by itself. The next
  pointer move sees it.
- **A camera change.** The `+0x114` mark stays until the next call to
  `0x486d95` (a move or a release), so a zoom or a rotation without a
  pointer move keeps it. The port does the same. A press runs the move
  first, so the sale always picks again at the press point.

The notes on `Game::pointed` and `Game::ctrl_held`, and on
`modifier_keys_do_not_change_the_buy_tools_pointed_object`, now say this.

Tests (`game::tests::wall_sale`, with an install, on the Goths' lot with
window 74 in hand and window 72 to sell):

- `control_click_sells_a_window_from_its_wall_and_keeps_the_window_in_hand`
  covers the mark, the silent press, the sale and its sound, the refund,
  the Undo stack, a second click that finds nothing, and Control let go.
  It then undoes the sale, which puts the window back and takes the refund
  back.
- `control_with_another_object_in_hand_moves_it` checks that the gate
  needs a door or window.
- `control_let_go_before_the_release_places_nothing` checks that, with no
  earlier press, the window stays in hand at a spot where it could stand.
- `a_release_with_control_let_go_measures_from_the_last_ordinary_press`
  checks that the window is placed there after an earlier ordinary click
  elsewhere.
- `the_panel_hides_the_wall_object_from_the_sale` covers the mark and the
  release over the panel.
- `a_coop_control_click_sends_sell_object_for_the_wall_object` checks the
  co-op sale.

### Residuals

These stay as the earlier entry's §2.5 left them:

- signal `0x91`;
- the tool's `+0x20` total;
- the panel refresh `0x487df3`;
- an occupied door slot under the placement bypass.

## (d) The build tools' refused presses

### Pool and Water start no drag when refused

The Wave 16 entry left this residual: "a refused or off-lot press still
starts the port's drag".

In 1.91 (Pool `0x48effb`, Water `0x497774`), each of these paths returns
before the drag object is made (`+0x34`, `0x48f1fb..0x48f233`):

| Path | Pool | Water |
| --- | --- | --- |
| Upper floor | `0x48f020` → `0x48f28f` | `0x497790` → … |
| Off the inner edge | `0x48f286` → `0x48f28f` | `0x4979ff` → … |
| Refused building | `0x48f17a` → `0x48f296` | `0x4978f3` → `0x497a0f` |
| Refused removal | `0x48f190` → `0x48f28f` | similarly |

A press that gets through always makes the drag, whether it changes a tile
or not. The sound only waits on the tile count.

The port already returned early on an upper floor. It now also clears the
drag when the press is off the inner edge or its build check refuses it
(`WaterPress::Refused`). So the release commits nothing, even on a tile
the tool could dig.

The build check is the press's one-tile plan from `sims-vm`, as in
Wave 16. 1.91's checks skip the tile lock under the placement bypass
(`0x48fbaf`, `0x498444`). Whether the port's planners do the same belongs
to `sims-vm`. Before this change, a press the plan refused started a drag
whose release the same plan refused, so clearing the drag commits nothing
new either way.

Test: `game::tests::ui_sounds::a_refused_or_off_lot_pool_or_water_press_starts_no_drag`.

**Not ported: the removal check.** `0x48fe8b` and its Water twin
`0x498127` also refuse some removals: off its bounds, and a tile under an
object (`0x48ffbd..0x4900ed`). The port has no matching press-time check.
A removal press that 1.91 would refuse still starts the port's drag, as
before. The release's plan then decides.

### The Wall press refuses the lot's edge and a locked tile

1.91's Wall press (`0x48af6f`) tests the press's tile before it snaps to a
corner:

1. **Off the inner edge** (`0x484a6e`). The tile must be inside
   `[world + 0x70] + 1 ..= [world + 0x74] - 1`, and the same with
   `+0x78`/`+0x7c` the other way.
2. **Locked** (`0x4887a4`). The tile must not have bit `0x20` in `Arry 8`.
   The placement bypass at `0x6e4ad4` skips this test (`0x4887bc`). That
   bypass is the port's `move_objects`.

Either refusal shows message 1 (`0x48b210`), plays the tool's limited
`UI_error` (`0x48b228`) and starts no drag. This holds whether the press
builds or demolishes, because the tests run before the mode is read.

The port's `wall_press_open` tests the bounds itself. Unless
`move_objects` is on, it then tests the lock with
`sims_vm::is_buildable_tile(world, x, y, 2)`. Level 2 leaves out the
ground floor's road test, which `0x4887a4` does not make. Before, the port clamped the corner to the lot
(`sims_vm::snap_wall_corner`) and started the drag. The port has no
message line, so message 1 is not shown, as for the other tools.

Test: `game::tests::ui_sounds::the_wall_press_refuses_the_lot_edge_and_a_locked_tile`.

**Boundary: the upper floor's support.** On a level above 1, a press that
builds (`+0x6c != 1`) has two more refusals:

- **No supported tile.** `0x48b041..0x48b140` looks at the four tiles
  around the corner, through the offsets at `0x6e486c`. Each is counted
  as unsupported when it is off the inner edge, locked (`0x4887a4`), or
  missing bit 0 of the level's tile flags (`0x489260`). When all four are
  unsupported, it shows message `0x20` (`0x48b209`) and plays the limited
  `UI_error`.
- **The corner check fails.** When the wall cursor's corner check
  `0x496cd6` fails, it takes the same refusal if the corner's own tile is
  unsupported (`0x48b1d3..0x48b207`). Otherwise it returns silently, with
  no drag.

The level's tile flags are `sims-vm`'s private `has_upper_support`, and
`0x496cd6` is not ported. Neither can be reached from `sims-game`, so
this boundary is left to a `sims-vm` change that exports the support test.

## What would reopen this

- A `sims-vm` export of the upper floor's support test and of the Pool
  and Water removal checks.
- A live capture showing the hand cursor over a family bin member, or a
  mark drawn on a Control-hovered door or window.
- Re-pinning the ratchet with holding on (§1.6 of the earlier entry).
