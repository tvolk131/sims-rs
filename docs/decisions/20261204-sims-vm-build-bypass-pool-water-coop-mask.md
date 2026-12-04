# sims-vm: the Build tools honour `move_objects`, co-op masks it, and Pool/Water removal follows 1.91

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/boot/{interactions.rs, buy_mode.rs, build_mode.rs, modes.rs, save/save_restore.rs}`
  - `crates/sims-vm/src/build.rs`, `crates/sims-vm/src/build/{support.rs, walls.rs, floors.rs, wallpaper.rs, terrain.rs, pools_roofs.rs, water.rs, land_diffs.rs, land_commit.rs, history.rs, commit.rs}`
  - `crates/sims-vm/src/build/lot_plans.rs` (new: the lot's Build planners)
  - `crates/sims-vm/src/buy.rs` (`BUILD_MODE_TYPE` is crate-visible)
  - tests: `src/build/tests.rs` (new), `src/boot/tests/live.rs`,
    `src/test_support.rs`, `tests/integration/cheats.rs`,
    `tests/integration/build_terrain_pool_roof/tools.rs`
  - this ADR

No other workspace crate changes, and `sims-game` builds and passes
unchanged. The public API only grows. The new items are
`Lot::placement_bypass` and the `Lot` planners `plan_wall_drag`,
`plan_floor_edit`, `plan_wallpaper_edit`, `room_wallpaper_faces`,
`plan_terrain_edit`, `plan_water_edit` and `plan_pool_edit`. Every free
`sims_vm::plan_*` keeps its signature and still plans without the bypass.
The free Pool and Water planners do change for their callers, `sims-game`
included (section 3): a Water removal drag with an object on any of its
tiles, dry ones too, is refused, and so is a Pool or Water drag with a
locked dry tile. The free Pool planner has no definitions, so it still
refuses any object on a pool tile and does not see a fixture on a dry
tile. The `Lot` planner applies the 1.91 rule.
`Saved::FORMAT` stays 18, `SNAPSHOT_FORMAT` 32, `PROTOCOL_VERSION` 12,
`ALBUM_FORMAT` 2 and `COOP_SNAPSHOT_VERSION` 3.
`crates/sims-game/tests/ratchet.txt` is unchanged (28/28).

All addresses are Complete Collection 1.91, read from
`cache/harness-runtime/sims-image-00400000.bin` (base 0x400000). The
evidence is a static trace. No live replay was run.

## Summary

| Item | Status |
|---|---|
| 1. Co-op masks `move_objects` at every `Lot` Buy and Build entry point | **Fixed** |
| 2. The Build tools' locks and the demolition's portal `CanDelete` honour the bypass | **Fixed**; `sims-game` hook below |
| 3a. Pool and Water test the lock (and bounds) on every tile of the drag, under the bypass | **Fixed** |
| 3b. Pool removal refuses only a pool fixture, on any tile of the drag | **Fixed** |
| 3c. Water removal refuses any object on any tile of the drag | **Fixed** |
| 3d. Grass paints a locked tile | **Fixed** |
| 3e. The Undo of a Pool removal restores the pool under the objects it left | **Fixed** |
| Other Pool/Water and Build differences | **Residual**, listed below |

## 1. The co-op mask

`move_objects` (`0x6e4ad4`) is one player's cheat flag. Lockstep peers
never share it, so a lot with a co-op session attached must run every
check strictly. `Lot::can_delete`, `Lot::buy_sell` and `Lot::wall_press`
already did this. The other entry points copied the raw flag into their
`Interpreter`: Buy pickup, move, put, recheck and commit
(`boot/buy_mode.rs`, 18 sites), mode change (`modes.rs`), restore
(`save_restore.rs`), the Build commits, and undo/redo (`build_mode.rs`,
`land_commit.rs`).

`Lot::placement_bypass()` is `coop.is_none() && move_objects`, and every
`Interpreter` a `Lot` builds now takes it. `Lot::move_objects()` still
reports the flag itself, so the cheat survives a detach.

Tests:

- `cheats::move_objects_is_masked_off_while_coop_is_attached` (installed):
  offline, the bypass deletes, picks up and moves onto an overlap. With
  co-op attached, the same overlap does not commit, and recheck, put,
  move, pickup and `can_delete` all refuse. After a detach the bypass
  works again.
- `boot::tests::live::the_placement_bypass_is_masked_under_coop`.

## 2. The Build tools and the bypass

The scene lock test `0x4887a4` rotates the tile into lot space, returns 1
when `0x6e4ad4` is set (`0x4887bc..0x4887c8`), and otherwise inverts Arry
8 bit 5. It has no bounds or road test. Every Build lock goes through it,
or inlines the same gate:

| Tool | Lock sites (all honour the bypass) |
|---|---|
| Wall build, room box | `0x496cd6` endpoints; `0x496e0e`/`0x496e3a` owner and across-edge tiles; `0x495386` owning tile |
| Floor lay and remove | `0x4886ed` cursor, `0x488d4e`, `CanLayFloor` `0x48918d` skipping `0x4891a1..0x4891ad` |
| Pool dig, remove, coping | `0x48fbaf`, `0x48ffa3`, `0x490146` |
| Water paint, remove | `0x498444`, `0x49823f` |
| Terrain vertex | `0x4918d5`/`0x4918fb` |
| Wallpaper | `0x49374d` face, `0x48a4b9` cursor, `0x48a51b` release |

Wall demolition (mode 1, `0x495079..0x495325`) runs no per-segment lock
test. For each type-8 portal on the owning tile it calls `CanDelete`
(virtual `+0x70` at `0x495128` → `0x423122` → `0x435440`), which returns
true under the bypass at `0x43544c`. Ordinary objects' required-edge bits
still apply (`0x49512f..0x495194`, `0x495292..0x49531c`).

The port:

- `support.rs` splits the lock out of `is_buildable_tile` into
  `buildable_tile(.., bypass)` and `locked_for_build(.., bypass)`.
- Each tile predicate takes the bypass: `tile_supports_build`,
  `tile_supports_wall_segment`, `wall_tiles_buildable`,
  `cardinal_wall_demolish_blocked_by_objects`, and
  `portal_group_cannot_delete`, which passes at once under the bypass.
- The planners pass the bypass on as a trailing argument:
  `walls::plan`, `floors::plan_floor`, `wallpaper::plan_wallpaper` and
  `room_faces`, `terrain::plan_terrain`, `water::plan_water` and
  `pools_roofs::plan_pool`.
- The commit and undo/redo re-checks in `commit.rs`, `land_diffs.rs` and
  `history.rs` use the interpreter's `move_objects`. That is the masked
  bypass when a `Lot` builds the interpreter.
- The public free planners pass `false`, so their lock results do not
  change. Section 3 changes their Pool, Water and grass results.

**`sims-game` hook.** The new `Lot` planners plan the way a live lot
should. They use the lot's definitions, its view rotation (0 while co-op
is attached, as the peers plan) and `Lot::placement_bypass()`. `sims-game`
should switch its `sims_vm::plan_*` calls in `game/build_mode.rs` (hover
at ~985–1170, press at ~1231–1664) to `self.lot.plan_*`. Its wall-press
gate (`wall_press_open(.., self.lot.move_objects())` at ~1389, which
reads `move_objects || is_buildable_tile` at ~2022) should pass
`lot.placement_bypass()`. Until it does, `sims-game` plans without the
bypass. Its commits already re-check with the masked bypass, so a locked
tile stays refused end to end, as before.

Tests:

- `build::tests::the_bypass_opens_locked_tiles_to_every_build_planner`:
  wall, across-edge neighbour, room box, floor, terrain, water and pool,
  each with the bypass off and on.
- `the_bypass_opens_a_locked_wall_face_to_wallpaper`: face and Shift
  fill.
- `the_commits_recheck_the_lock_with_the_interpreters_bypass`: floor,
  wall, pool and terrain.
- `boot::tests::live::the_lot_build_tools_take_the_masked_bypass`: the
  `Lot` planners and commit, off, on and under co-op.
- `cheats::the_goth_lot_build_tools_take_the_masked_bypass` (installed,
  House05): a locked floor tile, and the demolition of the wall that holds
  window 72 with its deletable flag cleared. Each is refused without the
  bypass, planned and committed with it, and refused again under co-op,
  for a plan made offline too.
- Existing: `wall_sale::the_placement_bypass_sells_an_occupied_window_with_its_occupant`.

## 3. Pool and Water

The four validators are Pool dig `0x48fa7b`, Pool remove `0x48fe8b`,
Water paint `0x498310` and Water remove `0x498127`. Each walks the whole
rectangle and tests the bounds (`1..size-1`) and the lock on every tile,
dry tiles included. The first refusal refuses the whole drag. None of
them asks `CanDelete`.

- **3a. Lock and bounds on every tile.** `land_tile_open` is the bounds
  check plus `locked_for_build`. `plan_pool` and `plan_water` run it on
  every tile before the transition filter. The port's road-floor rule no
  longer applies to Pool and Water.
- **3b. Pool removal.** The swimmer check runs on pool tiles only
  (`0x49000b..0x490085`). On **every** tile, the ground grid and slot walk
  (`0x4900a6 → 0x43f331`, `0x4900d1 → 0x43f379`) resolves each object's
  master (`0x45728d`). It refuses with `0x2d` only for master OBJD word 69
  == 7 (`0x4900c4..0x4900cc`), which covers ladders, diving boards and
  slides. Other objects stay where they are. The bypass does not lift this
  check. `pool_removal_refuses` does this whenever definitions are known.
  The `Lot` planner and the lot's commit pass them through
  `LandChecks::definitions`. An object without a master refuses (1.91
  would read through a null pointer). The free `plan_pool_edit` has no
  definitions, so it keeps refusing any object on a pool tile.
- **3c. Water removal.** Any ground grid head object refuses, on any tile
  of the drag (`0x498297..0x4982a4`; `0x2d`/`0x23`). This check reads no
  bypass. `tile_supports_water_remove` now reads the tile's ground
  object list (`tile_objects`, which skips the Buy and wall cursors) in
  place of the coordinate scan.
- **3d. Grass.** `0x4848ef` tests only the inner bounds (`0x484908 →
  0x484a6e`), so a locked tile takes grass with or without the bypass.
  `is_grass_tile_editable` drops the lock test. The tile-tool test that
  expected a locked-tile refusal now expects the paint.
- **3e. Undo of a removal.** A removal can leave a chair on the pool.
  The Undo used to re-check the restored tiles as a fresh dig, refuse
  the chair, and stick at the top of the undo stack. 1.91's Undo restores
  the saved array with no validator (`0x48f304`). `pool_changes_allowed`
  now asks `pool_restore_open` of the tiles an Undo makes pool again: the
  dig's ground checks, the lock, no pool fixture, and no person standing
  on the tile (a port guard, so a Sim is not dropped into the water).
  Ordinary objects stay, under the restored pool. The history keeps no
  record of which objects were there at removal, so an ordinary object
  placed since (for example by Buy Undo) stays under the pool too.
  The dig, its Redo and the commit still refuse every object. The
  regression `undo_and_redo_enforce_live_terrain_pond_and_pool_guards`
  now puts a Sim, not a plain object, on the dry tile.

Tests:

- `one_locked_tile_refuses_the_whole_pool_or_water_drag`
- `pool_removal_refuses_only_a_pool_fixture_anywhere_in_the_drag`
- `water_removal_refuses_any_object_on_any_tile`
- `grass_paints_a_locked_tile`
- `a_pool_removed_around_a_chair_undoes_and_redoes`
- The fixture test includes a type-0 part whose group master is type 7,
  behind an ordinary object at the head of the tile's list, so a test of
  the head alone or of the part's own definition would not pass. A
  control part under a type-0 master passes, so the refusal comes from
  the master's type and not from a failed lookup.

## Residuals (not ported)

- **Wall demolition locks.** 1.91 runs no per-segment lock in demolition
  mode. Without the bypass, the port still refuses a demolition next to a
  locked tile. 1.91 gates locks at the press and endpoint instead
  (`0x48afbd`, `0x48b296`, `0x48b417`), and the free planners have no
  press.
- **Road floors.** The road rule stays everywhere except Pool and Water
  (`0x4887a4` has none). The grass check keeps its pool, water and floor
  exclusions, which are port-only.
- **Pool/Water report items 5–8** (object whitelist on dig and paint, the
  directional wall rule, Water flatness, the non-`0xff` byte predicates)
  and **item 10** (incremental masks and the coping pass) change planner
  shapes beyond this wave.
- **Item 9.** 1.91's Water edits only Arry 10, but the port's basin
  depression and fill stay. They skip locked vertices in planning and
  re-check them the same way at commit, so the basin never deforms locked
  land.
- **Items 11–15 and 18** are `sims-game` press, sound, timing and
  cost-tag behaviour.
- **Item 16** is the aggregate Pool refund rounding. It is the same at
  stock prices.
- **Item 17** is `sims-render` preview eligibility.
- **Commit re-checks cover the changed tiles only.** The Pool and Water
  commits (`land_diffs.rs`) re-check the wet/dry transitions a plan makes,
  as before this change. They do not re-check the whole rectangle, and
  they do not re-check tiles whose connectivity byte alone changes. The
  plans do not carry their rectangle. A plan made earlier therefore still
  commits in three cases:
  - it was made with the bypass, then committed after the bypass went off
    or co-op was attached, over a locked tile of the drag that it does not
    turn wet or dry (a dry tile of a removal, or an existing pool tile of a
    dig, whose connectivity byte it rewrites);
  - a fixture or object appeared on such an unchanged tile after planning;
  - a removal Undo restores the pool under an object that came back
    afterwards (for example by Buy Undo).

  A plan from the free planners never has the bypass. `sims-game` plans
  immediately before it commits. The lockstep protocol has no Pool or
  Water command, so co-op peers never replay these plans. 1.91's release
  and Undo run no validator at all (report items 13 and 14).
  **Reopen:** carry the rectangle with an additive `Lot` plan type, and
  re-validate the whole drag at commit under the current bypass.
- **History replay.** Wall, floor and wallpaper Undo/Redo replay their
  saved cells and do not re-check locks. Terrain, Pool and Water Undo/Redo
  re-check with the current masked bypass. An edit made under the bypass
  may then fail to undo or redo once the bypass is off: `Lot::undo()`
  returns `false` and the entry stays on top of the stack until the bypass
  is back. This asymmetry predates this change. 1.91 restores every array without a validator.
- **The portal guard under the bypass.** Under the bypass the wall
  planner passes every portal. The commit's `can_delete` still applies
  the port's reserved-object guard first (a type-7 or word-42 global
  controller), so such a portal could plan and then fail at commit. No
  installed portal has those words.
- **The `sims-game` press gate** reads the raw flag
  (`build_mode.rs` ~1389, ~2022). Under co-op, a client with the cheat on
  can start a drag the strict press would refuse. Its peers still apply
  the command strictly. The hook above (`lot.placement_bypass()`) closes
  this.
- **`cTileTool`** (`0x49249b`, `0x492334`) edits the lock bit itself,
  outside the bypass.

Reopen if a live trace shows a pool fixture outside the grid walk, or a
demolition lock that 1.91 enforces per segment.
