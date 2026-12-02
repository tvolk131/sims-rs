# VM build-over-door and portrait residuals

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/placement/{portal_walls.rs, removal.rs, turn.rs, find.rs}`
  - `crates/sims-vm/src/build/{walls.rs, commit.rs, history.rs, support.rs, types.rs}`
  - `crates/sims-game/src/game/{build_mode.rs, coop_shell.rs}` (the plan's view rotation, co-op build-over)
  - `crates/sims-vm/src/buy/{commit.rs, types.rs}`
  - `crates/sims-vm/src/both_ways.rs`
  - `crates/sims-vm/src/primitives/{ui_effect.rs, generic/outfit_editor.rs}`
  - `crates/sims-vm/tests/integration/build_terrain_pool_roof/{wall_refunds.rs, parity.rs}`
  - `crates/sims-vm/tests/interpreter/{outfit_editor.rs, ui_effect/character_names.rs}`
- **Amends:** the Residuals section of
  `20261202-vm-parity-residuals-634-637.md`. This entry closes its
  build-over-door, segment refund rounding, one portal per segment,
  `BMP_` deletion, portrait setup names and explicit view centre items, and
  narrows its pick-up item.

Public additions: `sims_vm::wall_segment_refund`,
`sims_vm::plan_wall_drag_in_view`, `BuildPrices::demolish_price` and the
`WallPlan::view_rotation` and `WallPlan::sold_segments` fields.
`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. `crates/sims-game/tests/ratchet.txt` is
unchanged. Every strict recording, Scenario 1–4 and 3B hash, `wire_golden`
and the 28 ratchet scenes stay bit-exact.

All addresses are Complete Collection 1.91.

## Decision 1: a door or window owns its wall's style

A wall the wall tool sells under has to carry a portal style, so the port
first had to give walls those styles the way the binary does.

- A portal is a tile of a group whose master has type 8 (`0x440a91`). Its
  class overrides three of the group's virtual functions:
  - **put** (`+0x58`, `0x4630d9`): the group's own put (`0x422c2f`), then
    `0x463159`, which gives each tile's wall the tile's style (definition
    word 46, `+0x5c`), then the room update (`0x476a18`).
  - **take-off** (`+0x50`, `0x4634f2`): first gives each wall plain style 1
    back, then the room update, then the group's own take-off (`0x422d86`).
  - **place test** (`+0x54`, `0x463314`): not ported (see Residuals).
- The wall is the one `wall_side` (`0x4358c3`) names. The cell is read and
  written through the lot's wall service (`0x4795c5` / `0x4797e2`), with the
  style set for the side's slots (`0x46328d`). Only tiles inside the lot's
  inner tiles count (`0x4631eb..0x463205`, `0x4635aa..0x4635c4`), as signed
  bytes.

**In the port.** `placement/portal_walls.rs` holds `is_portal_group`,
`portal_walls` and `set_wall_style`. `take_off` calls `portal_walls(false)`
before the group's tiles leave, and `put` calls `portal_walls(true)` after
they land. Lot load does not run `put`, so a loaded wall keeps the style
saved with the lot.

**Tests:**

- `picking_a_window_up_and_putting_it_back_restores_its_wall_style`
  (install-gated, Goth `House05`). Picking window 72 up puts it back at the
  clicked tile (`0x4215e6`), so the wall keeps style 22. Hiding the cursor
  off the lot (`0x487d4e`) leaves it at style 1. Snapping back restores 22.
  On the old code the wall stayed at 22 while the window was off the lot.
- `build_parity_locked_tiles_sloped_fences_upper_perimeter_and_wall_object_blocking`
  now gives its synthetic portal's segment style 3. That is the style a put
  would have given it, and the style the wall tool's sale requires.

## Decision 2: building over a door sells it, and the wall tool's sale matches `0x496f84`

The wall tool has two callers of the sale `0x496f84`.

- **Demolish** (`0x4960a2..0x496195`), as before.
- **Build over an existing segment** (`0x496016..0x49609d`, then
  `0x496050`). If the segment's style is one of 3, 5, 6, 0xf, 0x16 or 0x17
  (`0x4960af..0x4960cc`), the tool sells the portal and re-reads the cell,
  which the take-off left at style 1 (`0x496088`). Any other existing
  segment is left alone (`0x496040` → `0x496332`).

`0x496f84` itself works like this:

- It walks the owning tile's objects. It keeps the first type 8 object
  whose rule bits, turned by its facing, include the segment's direction.
- It reads the value **before** the take-off: `0x43219a` at `0x49707a`,
  then `ftol(value * 0.8f + 0.5f)` (`0x49707a..0x497099`).
- It takes the portal off and deletes it, then returns after the first
  sale (`0x4970ee` → `0x49710c`). So at most one portal is sold per
  segment.
- The segment's own demolish refund truncates: `ftol(cost - price * 0.8f)`
  (`0x4961f3..0x496205`). The preview (`0x4938c9`) rounds.
- The segment's price is the wall price table `0x6e5838` (read at
  `0x4961f6`; also `0x47b0c9`, `0x495e6d`, `0x495fb3`). The table is zeroed
  `.bss`, and only the five built-in styles write it (1, 2, 12, 13, 14 at
  `0x4cd488`, `0x4cd4dd`, `0x4cd585`, `0x4cd531`, `0x4cd5d9`). So a segment
  a door or window styled refunds nothing for itself.
- The tool works in the camera's frame. It unturns the segment's tile
  (`0x496fcc`, `0x434f58((-r) & 3)`) and turns each object's rules by
  `((-facing & 7) >> 1) - r` (`0x497022`, table `0x6f4670`). The camera's
  west and north sides are world west and north in rotation 0, south and
  west in 1, east and south in 2, and north and east in 3. So in rotations
  2 and 3 a world west segment is read from the tile to its west, as that
  tile's east side; in rotations 1 and 2 a world north segment is read
  from the tile to its north, as its south side.
- Before any of this the build branch runs the occupied check on every
  segment (`0x49532a` → `0x495330` → `0x496cd6`, `0x496ea8..0x496f4b`), and
  the flat-ground check `0x494efc` for a wall style. Both run before the
  segment is asked whether it exists, so a person or an in-use object
  beside an existing wall refuses the whole drag.
- The take-off (`0x4634f2`) gives plain style 1 back to every wall the
  portal's tiles stand against, not only the dragged segment's. The tool
  works through the drag one segment at a time and reads each cell afresh
  (`0x495f41`). After a two-tile window sells off its first span, the
  second span is a plain wall: it sells nothing, and when demolished it
  refunds the plain wall's price. The demolished segment's own refund is
  priced by the style read before its sale (`edi`, `0x4960a9`).
- Only demolition asks `CanDelete`, of the portals on the tile that owns
  the segment in the camera's frame (`0x4950d9`, `0x495128`); it passes
  over the portals across the wall (`0x49529f`). The sale itself takes the
  portal off and deletes it with no Buy Mode check (`0x4970ee`), so
  building over an undeletable door still sells it.
- Undo runs the child records (the portals' puts) first, then compares
  and restores the wall snapshot (`0x492f82`, `0x493f2d..0x493f65`).

**In the port:**

- `plan_wall_drag` handles both the build-over branch and the demolish
  branch through `wall_tool_portal` (`build/support.rs`), with the native
  portal-style gate (`PORTAL_WALL_STYLES`). `camera_face` picks the owning
  tile and side for the plan's view rotation. Each sale happens as the
  drag reaches its segment: `plan_portal_take_off`
  (`placement/portal_walls.rs`) writes style 1 at once to every wall the
  sold group's tiles stand against, so later segments read the plain wall,
  and the plan's after-state matches what the take-offs leave.
- `WallPlan::removed_objects` lists the sales in drag order, and
  `WallPlan::sold_segments` the segments that sold them.
- `plan_wall_drag_in_view` takes the view rotation and records it in
  `WallPlan::view_rotation`; `plan_wall_drag_with_catalog` plans in
  rotation 0. The single-player Build Mode plans in the lot's rotation.
  The demolition checks (`cardinal_wall_demolish_blocked_by_objects` and
  the commit's `CanDelete` loop) use the same owner tile.
- Existing cardinal segments now pass `cardinal_wall_occupied`
  (`0x496cd6`) before the existing-segment test. The flat-ground check
  already ran first (`tile_supports_wall_segment`).
- `BuildPrices::demolish_price` returns 0 for any style but the five
  built-in ones, and the demolish refund uses it.
- The old `detached_wall_objects_on_tile` and
  `object_missing_required_wall` are gone. They removed any wall object
  left without a wall, with no style gate and every match on the tile.
- `build_commit_wall` finds each sale again on the live lot from
  `sold_segments`, in the plan's rotation, and refuses unless it finds the
  same portals in the same order. It runs on a copy of the world and
  publishes it only when the commit succeeds, so a sale that refuses or
  faults part-way leaves the lot as it was.
- The sale goes through `wall_tool_pick_up` and `wall_sell`, which skip
  Buy Mode's pick-up and delete checks. `wall_sell` takes the value read
  before the pick-up (`Sale::WallTool { value, .. }`).
- `wall_segment_refund` truncates the segment's refund. The planner's
  `net_cost` uses it for demolished segments.
- Undo writes the before-cells, snapshots the level's walls, puts the
  portals back and then restores the snapshot. The walls as they stood
  before the edit win over the styles the puts give (`0x463159`,
  definition word 46), on dragged spans and any other. Redo sells the
  portals, then writes the after-cells.
- Co-op sends a build-over sale on a north wall as a `PlaceWall` edit,
  which each peer plans as the same build-over. The co-op preview plans
  in rotation 0, as the peers do.

**Tests:**

- `a_wall_built_over_a_window_sells_it_and_keeps_the_wall`
  (install-gated, Goth window 72):
  - the plan removes `[72]` at `net_cost` 0;
  - funds and the architecture line move by the 80 % refund;
  - the wall's segments stay and its portal slot goes to style 1;
  - Undo restores funds, the window and style 22 exactly, and Redo
    matches.

  On the old code the plan skipped the existing segment and removed
  nothing.
- `a_demolished_segment_refunds_80_percent_truncated`: a segment priced 7
  refunds 5. The old rounding gave 6.
- `a_portal_styled_segment_refunds_nothing_for_itself`: a style 22
  segment demolishes at `net_cost` 0 although the style table prices 22
  at 70. The old code refunded 56.
- `an_object_in_use_beside_an_existing_wall_refuses_a_drag_over_it`: on
  the old code the existing segment was skipped and the plan was valid.
- `building_over_a_door_finds_it_in_the_cameras_frame`: a portal on the
  east tile of a west wall is sold in rotations 0 and 1 and not in 2 and
  3, where one on the west tile is. The old code ignored the rotation.
- `building_over_one_segment_of_a_wide_window_plans_both_walls_plain`: on
  the old code the second tile's wall kept its portal style in the plan.
- `demolishing_both_spans_of_a_wide_window_refunds_the_second_as_plain_wall`:
  the window sells off the first span, and the second refunds the plain
  wall's 5. The old plan refunded neither.
- `a_rotated_demolition_asks_the_cameras_owner_tile_to_delete_its_portals`:
  an undeletable door on the east tile refuses the demolition in rotations
  0 and 1 only. The old check refused in every rotation.
- `a_wall_built_over_an_undeletable_window_still_sells_it`
  (install-gated): Goth window 72 with its deletable flag cleared. The
  old commit refused.
- `undoing_a_wall_built_over_a_window_keeps_the_saved_wall_style`
  (install-gated): Goth window 72 over a wall saved at style 3 gives
  style 3 back on Undo. On the old code the window's put left 22.

## Decision 3: the UI Effect portrait setup keeps character names in `Cells`

`Interpreter::character_names` is now a field of `both_ways::Cells`. It is
copied by `of` and `copy`, lent by `on`, compared by `same`, and written
back by `keep` after every borrow succeeded. The cells that UI Effect's
portrait setup builds (`0x4e9652`) therefore isolate the names. This covers:

- the factory (`0x440b2d`);
- the explicit view centre search (`0x4e96dd`, `0x4347f0`) and the overlap
  probe (`0x433a1a`, `0x433a35`);
- each tile's or start's trial.

A dropped setup leaves no name behind. The trial plumbing that carried
names beside the cells (`Names`, a third `Trial` field) is gone.

**Tests:**

- `character_names_are_isolated_compared_and_kept` (unit, `both_ways.rs`).
- `a_name_the_factory_makes_leaves_with_a_put_that_faults`: the temporary
  person's Init makes a character and every tile's Placed callback faults.
  On the old code the name stayed.
- `a_name_the_view_centre_search_makes_leaves_with_its_fault`: with view
  centre `[3, 4]`, an obstacle's function 5 makes a character and then
  errors. On the old code the name stayed. When it returns false instead,
  the name is kept.
- `ui_effect_keeps_only_the_kept_runs_character_names` moved into the same
  module, unchanged in substance.

## Decision 4: the Outfit Editor deletes the `BMP_` portraits the port wrote

Routines 24 (`0x450178`) and 29 (`0x4503ad`) call `0x4e90c9` on the
person's type (`0x4572af`) before `0x4eb0cc`. `0x4e90c9` does the following:

- It finds the type in the person table (`0x4e9753`, `0x4e8c0d`) and its
  definition's file (`0x4e893e`).
- It continues only if that file is writable (vtable `+0x20`).
- It finds and deletes `BMP_` 2002 to 2007 (vtable `+0x38`, `+0x80`).

**In the port.** `delete_portrait_bitmaps` uses `in_portrait_table` and
`is_portrait_file_writable`. It removes the file from
`World::generated_portrait_2002`, and removes from `World::saved_portraits`
every type whose portrait file is that file.

**Test:** `generic_calls_24_and_29_delete_the_bmp_portraits_of_a_writable_file`
covers both routines, writable and not. A second type in the person's
file loses its saved portrait with it, and a type of another file keeps
its own. On the old code both sets were kept.

The control panel redraws (`[0x6f2a58]+0xb0`, `0x4ceceb(0x20000000)`) are
at `0x44ff5a` (16), `0x4501a1` (24), `0x4503d6` (29), `0x450514` (31) and
`0x450643` (30). They are presentation, belong to the host, and are not
emitted.

## Residuals

- **Portal place test.** `0x463314` (a plain wall at the tile, placed at
  its centre) is not ported. Buy Mode tests a group's tiles through its own
  path.
- **Room update and redraw.** The portal put and take-off call the room
  update `0x476a18`, which the port's room rebuild covers on commit, and
  the cutaway redraws (`0x5408a6` → `0x540d1a`, `0x540cfc`), which are the
  house view's.
- **Old-version fix-up.** `0x4640ea`, the portal's load-time fix-up for
  old lot versions, is not ported. Stock lots load with their saved styles.
- **Plan-side take-off.** The planner has no definitions, so
  `plan_portal_take_off` resets every tile's wall, including a tile whose
  definition word 46 is 0, which `0x4634f2` skips. It also only sees the
  plan's level. The commit's real take-off is exact, and the commit
  writes the plan's after-cells over it.
- **Co-op rotation.** Co-op wall edits plan in rotation 0
  (`plan_wall_drag_with_catalog`), and so does the co-op preview; the
  original would use each player's camera. Only north segments travel as
  wire edits, so a build-over sale on a west segment is not sent.
  Carrying a rotation or a west edit in the wire format would change
  `PROTOCOL_VERSION`.
- **Occupied check at commit and on diagonals.** The commit re-checks
  occupancy only for segments it adds. An existing segment the plan
  built over, or left alone, is not re-checked, and an existing diagonal
  is not checked in the plan. The single-player plan is re-made on every
  cursor move.
- **Untested paths.** No test covers Undo restoring an undragged span of a
  two-tile window, or co-op sending a build-over sale. The synthetic
  fixtures have no multi-tile group whose put styles walls, and the co-op
  dispatch has no build-over fixture.
- **Stale build-over plans.** The commit finds a plan's sales again but
  does not look for a portal placed since on a dragged segment the plan
  left alone. Build Mode re-plans on every cursor move.
- **Pick-up callback.** The value is now read before the pick-up, as
  natively. The port still takes the portal off through the Buy tool's
  pick-up, which runs `USER_PICKUP`; the native take-off has no such call.
  No stock portal's `USER_PICKUP` changes the lot, and no test covers a
  callback that changes the value or the first match on a tile with two
  portals.
- **Truncation equivalence.** `wall_segment_refund` computes the segment
  refund on its own, which matches `ftol(cost - price * 0.8f)` while the
  accumulated cost is not negative. The preview's rounding and the commit's
  truncation agree for every stock price, which are multiples of 5. The
  cost label shows the plan's truncated `net_cost`.
- **UI price tables.** `sims-ui`'s build catalog and the co-op wire's
  price table still list styles 22 and 23 at the wall's price. Only the
  demolish refund reads a door style's price, and it now goes through
  `demolish_price`, so they are left unchanged.
- **`BMP_` on disk.** A `BMP_` 2002 that a writable file had on disk
  (`Library::has_portrait_bitmap`) is not deleted by routines 24 and 29.
  Recording that would need `Saved` to hold a deleted-bitmap set, which
  is a format change. `BMP_` 2003 to 2007 are the interface's and not kept.
- **Verification.** Portal styles are verified against the Goth lot's
  saved styles (window 72 at style 22). The wall tool, `0x4e90c9` and the
  name isolation are verified from the disassembly and from synthetic and
  install-gated fixtures. No capture was compared against them.
