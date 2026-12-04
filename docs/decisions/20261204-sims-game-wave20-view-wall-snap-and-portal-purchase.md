# The Wall tool's corner rounded in the view, and Build list doors and windows, in `sims-game`

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only.
- **Follows:** the two `sims-game` hooks of
  [the catalog doors and windows and view snap entry](20261204-sims-vm-portal-group-purchase-and-view-snap.md)
  (#811): "Wave 20: arming from the Build list in `sims-game`" and "Wave
  20: the one-line `sims-game` switch".

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` stays 12 and `ALBUM_FORMAT`
stays 2. The ratchet's 28 scenes are unchanged, and so is `ratchet.txt`.

All addresses are from the 1.91 image, read at base 0x400000. This is
disassembly only, with no new live capture.

## (a) The Wall tool rounds its corner in the view (`0x48b717`)

The Wall tool's three rounding sites in
`crates/sims-game/src/game/build_mode.rs` (the drag, the hover and the
press) now call `sims_vm::snap_wall_corner_turned(fine, active, rotation)`
instead of `snap_wall_corner(fine, active)`. `active` is still
`self.lot_shape.size`. The terrain tools' rounding is unchanged, as #811
left it.

**The rotation.** `Game::wall_snap_rotation` gives the rotation of the
view the player sees:

| | Rotation |
| --- | --- |
| Offline | `Lot::view_rotation()`, which `Game::sync_view` keeps equal to the camera's |
| Co-op | the camera's own (`view.camera.rotation`) |

In co-op the lot's view rotation is not synced (`sync_view` returns
early), so it may not match the screen. Nor is the lot's view centre
pick. When the session ends, the co-op teardown (`finish_coop_teardown`)
now calls `Game::sync_view`, which sets both from the camera. Without
that, the first offline press after leaving would snap in the session's
stale rotation until the camera next moved, and so would the press check
and the plan. 1.91 rounds the cursor in view
space before it turns the corner back to the lot. The rounding is
therefore a property of the local screen. It is not shared simulation
state.

**How this fits with Wave 19's rotation 0.** The co-op Wall press
(`wall_press_at`) and the drag plan and preview
(`plan_wall_drag_with_definitions`) still use rotation 0. That rotation
decides which wall a corner's tiles own and lock, so every peer must
use the same one. The snap only chooses the corner:

- it gives a lot corner, which is then sent as data, so every peer
  gets the same corner;
- the press check and the plan then read that one corner in rotation 0.

The only case where the snap rotation changes the corner is a half-tile
tie on a reflected axis, and there the local view's rounding is the one
1.91 shows. Offline, the snap, the press, the plan and the preview all
use the lot's view rotation, as before.

**Tests.** In `game::tests::wall_snap`:

- `the_wall_tool_rounds_a_half_tile_tie_in_the_view` turns the camera to
  rotation 1, and in co-op enters Build Mode through the session. It
  finds a screen point that unprojects to exactly the lot point
  `[128, 136]`. Through `Game::press` and `Game::hover`, offline and in
  co-op:
  - a press there starts the drag at the corner `[8, 8]`, where rounding
    the lot point would give `[8, 9]`;
  - a drag from the corner `[8, 10]` onto the point ends at `[8, 8]`;
  - at rotation 0 the same point still gives `[8, 9]`.
- `leaving_coop_rounds_the_wall_corner_in_the_cameras_view` leaves a
  session whose lot rotation (0) and centre pick differ from the
  camera's (rotation 1). The lot then has the camera's rotation and
  centre pick, and the press at the tie starts at `[8, 8]`.

`ui_sounds`'s Wall press helper now checks its corner with the same
rounding.

## (b) Doors and windows from the Build lists

### Offline: audited end to end

`select_build_item` arms a Build list object
(`buy_selected = Some(guid)`). Its first move into the house calls
`buy_start_from(.., CatalogSource::Build, ..)`, which #811's factory now
builds as portal tiles. After that the Buy cursor's own path takes it
through every step. The audit found no `sims-game` change was needed for:

- the place sound on the press;
- the walls the held group cuts, and gives back when it is hidden,
  turned, let go with Escape or dropped by a tool change;
- the price, charged to architecture (`0x487b09`);
- the repeat arm after placement (`+0x76`);
- Undo and Redo.

**The Control-click sale.** With a door or window in hand, a Control-click
on a placed one sells it through `Lot::buy_sell_wall_object`
(`0x48654d`). The refund is 80% of its value, and the sale's Undo record
keeps that refund (`0x4866a8`). Undo therefore charges back the refund,
not the full value. That differs from the Hand Tool's sale, whose record
keeps the unscaled value (`0x487e85`).

**Tests.** In `crates/sims-game/tests/integration/build_list_doors_windows.rs`
(these need `SIMS_INSTALL`, on the Goths' house):

- `a_door_from_the_build_list_is_placed_undone_redone_and_sold`
- `a_window_from_the_build_list_is_placed_undone_redone_and_sold`

Each one clicks the first object on the Doors or Windows list and moves
the pointer over the house until the object fits on a plain wall. It
then checks:

- the walls are cut;
- Escape and a tool change each give the walls back;
- a full turn leaves the same cut;
- the place sound plays;
- funds and architecture spending go down by the price, and the object
  is armed again;
- Undo and Redo;
- the Control-click sale of the tiles the purchase put on the lot, its
  refund of 80% of their value, the tiles leaving the lot, and its Undo
  putting them back.

### Co-op: refused as it is chosen

Every peer refuses a new object's `BuyBuildEdit::BuyObject` unless its
issuer is in Buy Mode (Protocol 12). A Build list object is never in the
Buy catalog. Before this change, co-op showed its marker, played the
place sound, cleared the selection and sent a `BuyObject`. The host then
refused it with a note. Nothing desynced, but the sound and the cleared
selection suggested the object had been placed.

Now `select_build_item` refuses a Build list object in co-op, the same
way it refuses one the household cannot afford:

- the Move tool's limited `UI_error`;
- nothing armed, and the list's selection cleared;
- the note "Co-op cannot place objects from the Build Mode lists yet."

As with the unaffordable object, the player's feedback is the error
sound and the cleared selection. The note is the game's debug note, as
for a co-op command the host refuses.

`commit_buy_coop` adds a second guard. It sends no `BuyObject` for a new
object from Build Mode, and plays the error with the same note. Moving,
selling and the co-op Control-click sale of a placed door or window are
unchanged: `MoveObject` and `SellObject` are allowed in Build Mode.

**Test.** `coop_refuses_a_door_or_window_from_the_build_list` (same
file) starts a co-op host and enters Build Mode through the session. It
then clicks the first door and the first window, and presses about the
house. It checks:

- nothing is armed, and the note is set;
- the limited error plays for the door. The window comes within the
  limiter's interval, so its error is dropped;
- nothing is sent: across ten pumps after the presses, no host refusal
  note comes back, as one would for a sent `BuyObject`;
- the walls and funds are unchanged.

## What would reopen this

- A decision to let co-op buy from the Build lists: `BuyObject` allowed
  in Build Mode, or a new Build edit. That needs a `sims-vm` change and
  perhaps a protocol bump. It is #811's residual.
- A capture showing that 1.91 rounds a tie differently than #811's model
  of `0x48b717`.
