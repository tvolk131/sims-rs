# Build Mode Tools & Refund Parity Against Complete Collection 1.91

**Date:** 2026-12-01
**Status:** Accepted

## Context

Complete Collection 1.91 implements Build Mode construction and demolition through
six tool classes (`cNewWallTool` / `WallUndoable`, `cNewWallpaperTool` /
`WallpaperUndoable`, `cNewFloorTool` / `FloorUndoable`, `cDirtTool` /
`cSimpleAltTool` / `cLevelDirtTool` / `cGrassTool`, `cWaterTool` /
`cWaterUndoable`, and `cPoolTool` / `cPoolUndoable`) plus `cWinRoofPanel` /
`cRoofUndoable`. Disassembly of `sims-image-00400000.bin` uncovered several
discrepancies in our Build Mode planners, live commit validators, refunds,
level-2 guards, and co-op `BuyBuildEdit` dispatch.

## Binary Ground Truth & Changes

| Tool / Rule | 1.91 Address(es) | 1.91 Behavior | Port Change |
| --- | --- | --- | --- |
| Locked border / river tiles & neighbor bounds (`FLAG_LOCKED = 0x20`) | `0x4887a4`, `0x489195`, `0x49374d`, `0x495386`, `0x496dcb..0x496e41`, `0x48fbc6`, `0x48ffb9`, `0x49845f` | Every Build tool checks `!(Arry 8 & 0x20)`; cardinal walls also require the adjacent tile across the edge to lie inside editable lot bounds (`1..active-1`) and be unlocked | Added `!is_locked_tile(world, x, y)` to `is_buildable_tile`, `tile_supports_wall_segment` (editable bounds + unlocked neighbor), `build_commit_wall`, and `build_commit_wallpaper` |
| Fence vs. standard wall support, upper slopes & pool checks | `0x494efc..0x4954d7`, `0x495592`, `0x4957b7..0x4957e6`, `0x478f76` | Non-fence standard walls require flat matching 4-corner elevation on both level 1 and level 2 (`0x49533d..0x495364`); level-1 fences (`2, 12, 13, 14`) bypass flatness & `FLAG_BUILDABLE`; diagonal and pool/pool cardinal checks call `IsPoolTile` (`0x478f76`), allowing dry/pool edges (`0x4954af`) | Replaced single-tile check with `tile_supports_wall_segment` in `plan_wall_drag_with_catalog` and `build_commit_wall` |
| Level-2 cardinal wall perimeter support | `0x4953c8..0x4954b9` | On level 2, cardinal `WEST`/`NORTH` walls succeed if either `(x, y)` or the neighbor across the wall has `FLAG_BUILDABLE` (`Arry 108 & 0x01`) | Added adjacent-tile `has_upper_support` fallback in `tile_supports_wall_segment` |
| Object iteration, diagonal type-9 skip, multipart in-use & forbid rules | `0x43f331`, `0x43f379`, `0x495543..0x4957a7`, `0x496ea8..0x496f4b` | `cTileObjectIterator` starts from the tile grid head (`Arry 3`/`103`) and walks occupied slots and back-links (`0x432823`); diagonal placement skips `type == 9` (`0x495551`); cardinal placement skips `data[34] != 0` in the person/in-use pass and checks multipart group siblings (`0x496ee0..0x496eff`), plus rotated `data[13]` forbid bits (`0x100..=0x800`) | Replaced coordinate scans with native `Cursor::on_tile` grid-and-slot traversal in `tile_objects`, added `object_group_in_use`, `tile_has_blocking_object`, `tile_has_person_or_in_use_object`, and `cardinal_wall_blocked_by_objects`, wired with `Catalog` in `plan_wall_drag_with_catalog` and `build_commit_wall` |
| Cardinal wall demolition object & portal protection | `0x4950ee..0x495322`, `0x423122`, `0x435440` | Refuses demolishing a cardinal wall when any ordinary non-person, non-portal object (`type != 8 && type != 2`) on either side requires that edge via `data[13] & 0x0f`, or when any portal (`type == 8`) on the owning tile fails `CanDelete` (`data[62] > 0`, `data[43] & 0x08 == 0`, or slot children across its multipart group) | Added `portal_group_cannot_delete`, `cardinal_wall_demolish_blocked_by_objects`, live `can_delete` check for all owning-tile portals, and exact `live_removed == planned_removed` equality in `build_commit_wall`, restricting auto-detach to portals (`type == 8`) |
| Floor lay & remove eligibility & object placement flags | `0x488d18`, `0x489007`, `0x488e2f`, `0x48913d..0x489326` | `cNewFloorTool` runs `CanLayFloor` (unlocked, `!IsPoolTile` `0x478f76`, flat 4-corner elevation, level `FLAG_BUILDABLE`, and `data[42] & 0x0001`) before selecting split vs. whole-tile; whole-tile removal additionally runs `CanRemoveFloor` (`data[42] & 0x0002`, plus `0x0200` on level 2), while split-half removal bypasses `CanRemoveFloor` | Aligned `tile_supports_build` with `0x48913d..0x48921b`, applied `tile_objects_allow_floor_lay` on every floor path, applied `tile_objects_allow_floor_remove` on whole-tile removal only, and emitted split-half targets for freestanding diagonals in Shift room-fill |
| Floor pricing & split-diagonal removal refund | `0x488e26..0x488e5b`, `0x488fb2..0x488fe9` | Direct overwrite charges full new price with no refund; full-tile remove refunds `floor(0.8 * old + 0.5)`; split-half lookup uses `floor_price(new_id) / 2` (`$0` on remove) | Aligned split-half removal in `plan_floor_edit` to `$0` refund (`0x488e2f`) while preserving 80% full-tile removal refund (`0x488fb2`) |
| Exterior `Shift` wallpaper fill & diagonal triangle mapping | `0x48a933..0x48ad67`, `0x48ab9c..0x48ac42`, `0x4937da..0x4938da` | `Shift`-clicking any wall face walks its room's tile list—including outdoor room `0`—matching split-diagonal room halves by geometric triangle direction (skipping fences & locked tiles); Ctrl-strip refunds 80% | Enabled outdoor room `Shift` fill and added `diagonal_triangle_to_side` / `diagonal_side_to_triangle` mapping across `plan_wallpaper_edit`, `room_wallpaper_faces`, and `plan_floor_edit` |
| Pond/Water removal refund & room refresh | `0x497dd5..0x497dfe`, `0x497a4b..0x497b36` | Painting pond water charges `$15/tile` (`0x6c619c`); Ctrl-removing pond water issues `$0` refund; commit/undo/redo send `0x91` (room rebuild at `0x47b29c`) | Set `WaterMode::Remove` net cost to `0`, rebuilt rooms unconditionally on Water commit/undo/redo, and retained port `heights_changed` refresh on Water height and Pool edits (native `0x85` at `0x47b281` belongs to terrain signals `0xbd`/`0xbe`) |
| Pool demolition swimmer guard | `0x49000b..0x490085`, `0x48f2de..0x48f3c9` | Walks the registered person vector (`[world + 0x14] + 0x84`) comparing `data[29] == pool_room_id` (error `0x2c`); valid demolition refunds 80% (`0x48f6da`, `$60/tile`); native undo/redo restore saved array and send `0x91` | Added `pool_room_has_swimmer` walking `world.people` directly in `tile_supports_pool_demolish`; port retains live guard checks on undo/redo as a safety invariant |
| Ground-tool level-2 refusal & emergency guard | `0x490a5c..0x490a9b`, `0x48f00d`, `0x497786` | `cDirtTool`, `cPoolTool`, and `cWaterTool` refuse on `level > 1` with error sound | Blocked `Terrain` and `Water`/`Pool` hover overlays and drags when `level > 1`, and guarded `press_build` on `lot.has_active_emergency()` |
| Co-op `BuyBuildEdit` dispatch & receiver (`PROTOCOL_VERSION == 12`) | `crates/sims-game/src/game/coop_shell.rs`, `crates/sims-vm/src/coop.rs`, `crates/sims-net/src/session/lockstep.rs` | Authoritative lockstep commands must match wire variants without silent truncation, partial edits, or bypasses | Sent only actual changed horizontal `WALL_NORTH` segments, rejected diagonal tiles in both UI and authoritative `SetFloorTile`, drove `Shift` wallpaper from `plan.changed_faces`, and added atomic `submit_command_batch` headroom checks to prevent partial drags/fills under backpressure |

## Invariants Preserved

- `Saved::FORMAT == 18` and `PROTOCOL_VERSION == 12` remain unchanged.
- `crates/sims-game/tests/ratchet.txt` and all 28 `SIMS_RATCHET` scenes are
  unchanged (`28/28 ok`), and zero `sims-vm` simulation hashes change.
- Roof pitch presets (`0.0`, `0.4`, `0.6`, `1.0`) and `HOUS 0` / `ROOF_META_ARRAY`
  persistence were audited (`cWinRoofPanel` `0x529b21..0x529d40`, `cRoofUndoable`
  `0x4904f2`) and confirmed intact.

## Protocol-Bound & Scope Residuals

1. **Co-op Build wire expressiveness (`PROTOCOL_VERSION == 12`):** Existing
   `BuyBuildEdit` variants encode horizontal `WALL_NORTH` walls only
   (`PlaceWall`/`RemoveWall` carry `(x, y, level)` without a segment bit), full
   floor tiles only (`SetFloorTile` has no `split_half`), cardinal wallpaper
   sides `0..=3` only (`SetWallpaper` has no diagonal side), and no Pool/Water/Roof
   commands (`SetTerrainHeight` remains unported). Supporting vertical/diagonal
   walls, split floors, diagonal wallpaper, and Terrain/Water/Pool/Roof in co-op
   requires a future coordinated protocol bump.
2. **Roof `HOUS 0` write-back on IFF export:** Live edits persist via
   `ROOF_META_ARRAY` (`0x7266`) inside `Saved` (`FORMAT 18`) across save/restore
   without bumping `Saved::FORMAT`.
3. **Portal deletion on wall demolition (`0x4950ee..0x495322`):** Ordinary
   non-person, non-portal objects (`type != 8 && type != 2`) requiring a
   cardinal edge now refuse demolition cleanly on both planning and live
   commit. Portals (`type == 8`) refuse when any tile of their multipart
   group is in use (`0x423122`), and otherwise detach/sell via
   `can_delete` + `buy_pick_up` + `buy_sell` inside `build_commit_wall`
   (refusing undeletable portals cleanly).
4. **Pool Undo/Redo live guards (`0x48f2de`, `0x48f3a3`):** Native
   `cPoolUndoable::Undo`/`Redo` restores the saved pool array directly and
   sends `0x91`; our port intentionally retains live occupant/floor/lock
   and swimmer safety checks on pool undo/redo.
