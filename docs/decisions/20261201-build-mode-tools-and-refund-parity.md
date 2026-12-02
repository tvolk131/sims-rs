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
| Locked border / river tiles (`FLAG_LOCKED = 0x20`) | `0x4887a4`, `0x489195`, `0x49374d`, `0x495386`, `0x496e3a`, `0x48fbc6`, `0x48ffb9`, `0x49845f` | Every Build tool checks `!(Arry 8 & 0x20)` before editing a tile (including the neighbor across a cardinal wall) | Added `!is_locked_tile(world, x, y)` to `is_buildable_tile`, `tile_supports_wall_segment` (both sides), and `build_commit_wallpaper` live validation |
| Level-1 fence vs. standard wall support | `0x494efc..0x4954d7`, `0x4957ad..0x4957e6` | Standard walls require flat matching elevation on `(x, y)` and cardinal neighbor; fences (`styles 2, 12, 13, 14`) bypass flatness & `FLAG_BUILDABLE` on level 1; cardinal walls allow dry/pool boundary edges (`0x4954af`) and refuse two adjacent pool/water tiles (`0x4957ad`) | Replaced single-tile check with `tile_supports_wall_segment` in `plan_wall_drag` and `build_commit_wall` |
| Level-2 cardinal wall perimeter support | `0x4953c8..0x4954b9` | On level 2, cardinal `WEST`/`NORTH` walls succeed if either `(x, y)` or the neighbor across the wall has `FLAG_BUILDABLE` (`Arry 108 & 0x01`) | Added adjacent-tile `has_upper_support` fallback in `tile_supports_wall_segment` |
| Diagonal wall object blocking | `0x495543..0x495578` | Any non-type-9 (non-cursor/controller) object on the tile blocks diagonal walls (error `0x0b`) | Updated `tile_has_blocking_object` to block on any visible, uncontained, non-cursor object on the tile |
| Cardinal wall object, person & in-use rules | `0x4955bb..0x4957a7`, `0x496cd6..0x496f4b` | Checks both sides of a cardinal wall for on-lot persons, in-use objects (`data[62] > 0`), and non-person rotated `data[13]` forbid bits (`0x100` N, `0x200` E, `0x400` S, `0x800` W) | Added `tile_has_person_or_in_use_object` and `cardinal_wall_blocked_by_objects` in `plan_wall_drag` and `build_commit_wall` |
| Floor lay & remove object placement flags | `0x48921d..0x48924c`, `0x4892e4..0x489326` | Lay requires every uncontained root object (`0x43f331(..., include_slots = 0)`) to have `data[42] & 0x0001`; remove requires `data[42] & 0x0002`, plus `data[42] & 0x0200` on level 2 | Added `tile_objects_allow_floor_lay` and `tile_objects_allow_floor_remove` in `plan_floor_edit` and `build_commit_floor` |
| Floor pricing & split-diagonal removal refund | `0x488e26..0x488e5b`, `0x488fb2..0x488fe9` | Direct overwrite charges full new price with no refund; full-tile remove refunds `floor(0.8 * old + 0.5)`; split-half lookup uses `floor_price(new_id) / 2` (`$0` on remove) | Aligned split-half removal in `plan_floor_edit` to `$0` refund (`0x488e2f`) while preserving 80% full-tile removal refund (`0x488fb2`) |
| Exterior `Shift` wallpaper fill | `0x48a933..0x48ad67`, `0x4937da..0x4938da` | `Shift`-clicking any wall face walks its room's tile list—including outdoor room `0`—painting/stripping all exterior faces (skipping fences & locked tiles); Ctrl-strip refunds 80% | Enabled outdoor room `Shift` fill in `plan_wallpaper_edit` and co-op `commit_build_coop` |
| Pond/Water removal refund & height/room refresh | `0x497dd5..0x497dfe`, `0x497a4b..0x497ad6` | Painting pond water charges `$15/tile` (`0x6c619c`); Ctrl-removing pond water issues `$0` refund; undo/commit rebuild rooms (`0x91`) and refresh person heights (`0x85`) | Set `WaterMode::Remove` net cost to `0`, rebuilt rooms unconditionally on Water commit/undo/redo, and wired `heights_changed` on Water height edits and Pool edits |
| Pool demolition swimmer guard | `0x49000b..0x490085` | Refuses demolishing any tile of a pool room while any on-lot person has `data[29] == pool_room_id` (error `0x2c`); valid pool demolition refunds 80% (`0x48f6da`, `0x6c5ff8 = 75`, `-0.8f`) | Added `pool_room_has_swimmer` to `tile_supports_pool_demolish` (enforced on both planning and live commit/undo/redo) |
| Ground-tool level-2 refusal & emergency guard | `0x490a5c..0x490a9b`, `0x48f00d`, `0x497786` | `cDirtTool`, `cPoolTool`, and `cWaterTool` refuse on `level > 1` with error sound | Blocked `Terrain` and `Water`/`Pool` hover overlays and drags when `level > 1`, and guarded `press_build` on `lot.has_active_emergency()` |
| Co-op `BuyBuildEdit` dispatch (`PROTOCOL_VERSION == 12`) | `crates/sims-game/src/game/coop_shell.rs` | Authoritative lockstep commands must match wire variants without silent truncation or misrouting | Restricted co-op wall submission to straight horizontal `Build`/`Demolish` lines, refused split-diagonal floor and diagonal-only wallpaper edits explicitly, and expanded `Shift` room-fill wallpaper before submission |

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
3. **Door/window deletion on wall demolition (`0x495111..0x4951cb`):** Native
   `cNewWallTool` checks portal objects (`type == 8`, vtable `+0x70`) and
   refuses wall demolition if a required-wall object is in use; our port
   reuses `can_delete` + `buy_pick_up` + `buy_sell` inside `build_commit_wall`
   (refusing undeletable or in-use objects cleanly).
