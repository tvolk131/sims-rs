# The lot's Build planners and the masked bypass, in `sims-game`

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only.
- **Follows:** the `sims-game` hook of
  [the Build tools, the bypass and Pool/Water entry](20261204-sims-vm-build-bypass-pool-water-coop-mask.md)
  (#821).

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` stays 12 and `ALBUM_FORMAT`
stays 2. The ratchet's 28 scenes are unchanged, and so is `ratchet.txt`.

## The change

In `crates/sims-game/src/game/build_mode.rs`, every Wall, Floor,
Wallpaper, Terrain, Water and Pool preview and press now plans through
the lot instead of the free `sims_vm::plan_*` functions. The Roof tool's
pitch and pattern planners take no lock or bypass, and stay as they were.

| Planner | Hover (drag) | Hover (Shift preview) | Press |
|---|---|---|---|
| `Lot::plan_wall_drag` | yes | | (the Wall press plans at the first move) |
| `Lot::plan_floor_edit` | yes | yes | yes |
| `Lot::plan_wallpaper_edit` | yes | yes | yes |
| `Lot::plan_terrain_edit` | yes | | yes |
| `Lot::plan_water_edit` | yes | | yes |
| `Lot::plan_pool_edit` | yes | | yes |

The commits already planned on the lot, so they are unchanged
(`build_commit_*` re-check with the masked bypass). `sims-game` has no
separate `room_wallpaper_faces` call: the room fill goes through
`plan_wallpaper_edit`.

What the lot's planners add:

- **Its placement bypass.** This is `Lot::placement_bypass()`: the
  `move_objects` flag, masked off while co-op is attached. The Build locks
  (`0x4887a4`) and the demolition's `CanDelete` of a door or window
  (`0x43544c`) pass under it.
- **Its definitions.** The Wall plan keeps a sold door's or window's tile
  (`0x463564`), as before. Among a pool tile's objects, Pool removal
  refuses only a pool fixture, that is, an object whose master has build
  type 7 (`0x4900c4`), or one whose master the port cannot resolve. Its
  lock, bounds and swimmer checks are as before.
- **Its rotation for the Wall plan.** That is the lot's view rotation, or
  0 while co-op is attached. Before, `sims-game` picked 0 when its own
  co-op controller was active. The host attaches co-op to its lot as the
  session starts, so for the host the two choices are the same.
  A joining peer's controller is active before its lot attaches (at
  `Welcome`, or with the host's snapshot). In that window the lot plans
  as if offline:
  - in its own view rotation;
  - with the bypass, if the player's flag is on.

  The difference never reaches the shared lot. A release in that window
  goes through the co-op commit, whose commands every peer applies
  strictly. The session takes no command until the peer is ready, so a
  plan that only the bypass made valid fails to submit, with the error
  message and sound. The host's snapshot clears the drag, and a release
  after the lot attaches replans in rotation 0.

## The press gates

- **Wall.** The press gate (`wall_press_open`, `0x48af8b..0x48afc4`) now
  takes `Lot::placement_bypass()` instead of the raw flag. Before, a co-op
  client with the cheat on could start a drag that the strict press
  refuses. The corner check after the gate is unchanged. Offline it is
  `Lot::wall_press`, which already took the masked bypass. In co-op it is
  `wall_press_at(.., false)`.
- **Pool and Water.** The presses (`water_press`) read the plan's
  validity, so they now follow the lot's planners. A fresh dig or paint
  over a locked tile is refused without the bypass and dug with it. With
  co-op attached, it is refused again. 1.91's Pool and Water presses
  (`0x48effb`, `0x497774`) call the same validators (`0x48fa7b`,
  `0x498310`), and those test the lock through `0x4887a4`. Nothing else
  at the press reads the bypass. A removal press, and a press on a tile
  already dug, still start a drag whose plan may be refused (see
  Residuals).

## Tests

All tests are in `game::tests::build_bypass`.

**`a_locked_tile_takes_the_masked_bypass_in_each_build_drag`** (open
pack). It drags the Wall, Floor, Pool and Water tools over a locked tile,
pressing and moving through `Game::press_build` and `hover_build`:

- **Strict:** the Wall, Pool and Water presses refuse. The Floor plan
  refuses. The release buys nothing.
- **With `move_objects` on:** each tool plans, and the release buys the
  edit (pool and water tiles dug).
- **With a co-op host attached and the flag on:** each tool is refused,
  as strictly. The Wall press is refused at its gate: it presses inside
  the locked tile, near a corner whose own tile is open, so the corner
  check after the gate would let it through. With the raw flag at the
  gate, this case fails.

The release's effect is read from the lot's floor and wall cells around
the tile, and from its pool and water flags.

**`the_wall_tool_demolishes_an_undeletable_window_only_under_the_bypass`**
(installed, the family lot the other installed tests open). Windows 72
and 73 have their deletable flag
cleared. A Control-drag of the Wall tool from corner `[26, 21]` to
`[26, 22]`:

- is refused strictly;
- with `move_objects` on, demolishes the wall (tile `[26, 21]`'s west
  segment goes) and sells window 72 with its refund;
- with co-op attached, is refused.

**`the_pool_tool_removes_a_pool_around_an_ordinary_object_and_undoes_it`**
(open pack):

- **Setup.** A pool dug by the lot, with an ordinary object moved onto
  it under `move_objects`. The free planner refuses this removal.
- **The removal.** With `move_objects` off, the Pool tool's Control-drag
  removes the pool, with the refund, and leaves the object at the head of
  its tile.
- **Undo and Redo.** Undo puts the pool back under the object. Redo
  removes it again.

**`the_pool_tool_refuses_a_removal_around_a_pool_fixture`** (installed,
the same lot, whose catalog has pool fixtures). The setup is the same, then the object's GUID is
switched to one whose master has build type 7. The removal plan stays
refused as the drag moves, with `move_objects` on too. The release
leaves the pool and the funds unchanged.

Three of the four tests fail with the free planners. The fixture test is
a guard: the free planner refuses any object on a pool tile, a fixture
included.

## Residuals

- #821's residuals, which are not ported:
  - the commit re-checks cover only the changed Pool and Water tiles;
  - history replay;
  - wall demolition locks;
  - report items 5–18.
- **The removal press.** The Pool and Water removal presses, and a press
  on a tile already dug, still start a drag whose plan may be refused. 1.91's removal check refuses silently at
  the press (`0x48fe8b`, `0x498127`), and the port draws the drag as
  before. This is press and sound behaviour, part of #821's items 11–15.

## What would reopen this

- A live trace showing the Pool or Water press reading the bypass
  outside its validator.
- A co-op Build command for Pool or Water. Peers would then need the
  lot's planners to replay it.
