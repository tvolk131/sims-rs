# Water edits only Arry 10 and paints on flat ground

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/build/` (`water.rs`, `types.rs`, `land_commit.rs`,
    `land_diffs.rs`, `history.rs`, `lot_plans.rs`, `preview.rs`,
    `terrain.rs`) and their tests
  - `crates/sims-game/src/game/build_mode.rs` and
    `game/tests/build_bypass.rs`
  - `crates/sims-render/tests/integration/pool_water.rs` (test only)

This closes items 7 (Water flatness) and 9 (the port-only basin) of the
Pool/Water report in
[the Build bypass entry](20261204-sims-vm-build-bypass-pool-water-coop-mask.md)
(#821). It follows the reopen plan in §2 of
[the stale Options presses entry](20261207-options-stale-presses-and-water-flatness.md)
(#867), which explains why the two had to land together.

All addresses are Complete Collection 1.91, read statically from
`cache/harness-runtime/sims-image-00400000.bin`.

## 1. No basin (item 9)

1.91's Water edits only `Arry 10`. The port's paint lowered each editable
corner of the painted tiles by one and turned their grass to dirt, and its
removal filled that basin back in from the dry bank. Both are gone.

- `water_drag` makes `Arry 10` diffs only. `WaterPlan` and
  `BuildHistory::Water` lose `height_changes` and `grass_changes`.
- The commit, Undo and Redo no longer match or apply terrain diffs and no
  longer call `heights_changed` for Water.
- `water_changes_allowed` loses its basin-vertex test and its `history`
  flag. `is_terrain_vertex_editable_inner` loses `allow_water`, which only
  the basin set.
- The preview applies `Arry 10` only.

**Render.** `sims-render` draws a pond tile as a sprite overlay at the
tile's current corner elevation (`Painter::water` in `scene/floors.rs`,
`0x4af9d3..`). It reads whatever heights the lot has, so a flat pond simply
draws at its flat level and the painter needs no change. (The basin's
lowered vertex used to shift that elevation; nothing lowers it now.)
`build_mode_dug_pool_and_painted_pond_render_and_invalidate_cache` now
paints its pond on flat ground at height 2 instead of lowering a basin
vertex. With `SIMS_INSTALL` set it passes at all three zooms and four
rotations: the pond pixels draw and the warmed `LotCache` misses. No
ratchet scene paints water.

## 2. Flatness (item 7)

**The reference.** The Water tool keeps its mode at `+0x2c` (0 paint,
1 remove) and an idle flag at `+0x30` (no drag held; the mouse-up at
`0x497e52` sets it). On each idle mouse move in paint mode (`0x497388` →
`0x49751e`), 1.91 records the hovered tile's four corner heights at
`+0x44` (`0x49754f..0x49758d`). Once the button goes down the copy stops
changing, so the drag keeps the corners of the tile it was pressed on.
(#867 read `+0x2c` as a press flag; it is the mode.) If the tile is
outside the scene's edit bounds (`0x49751e..0x49754d`,
`[0x6e5528]+0x70..+0x7c`, each side exclusive), it records zeros instead
(`0x497592..0x497599`). Those bounds are the box round the lot's turned
corner tiles (see `pick.rs` `view_bounds`), so "inside" means the lot tile
lies in `1..=size - 2` both ways. `water_press_reference` computes this,
and the plan carries it as `WaterPlan::reference`.

**The validator.** The paint validator `0x498310` checks, in order:

1. the rectangle's bounds;
2. that the reference is flat, its four bytes the same
   (`0x49838e..0x4983a6`, message `0x11`);
3. for each tile, wet or dry: the tile gate, then corners exactly equal to
   the reference (`0x49849f..0x4984cf`, message `0x11`), and only then the
   pool-byte and object tests.

`water_drag` follows that order. Removal (`0x498127`) reads no heights and
is unchanged.

**One reference per drag.** 1.91's validator reads the press's copy on
every drag move. The release (`0x497e52` → `0x497c07`) commits the last
preview that validated and runs no validator of its own. The port keeps
one reference per drag in three places:

- The Water press checks its own tile against the reference it records
  (`Lot::water_drag_refused`). A sloped press tile is refused at the
  press with the limited `UI_error`.
- Each drag move in `sims-game` replans with the press plan's reference
  through the new `Lot::plan_water_drag`. It does not read the press
  tile again.
- The commit re-check (`water_drag_still_plans`) validates the drag
  against `plan.reference`. This re-check is the port's guard, not
  1.91's: it refuses a plan whose world changed after it was planned.

So ground that moves under a drag (only an out-of-band world edit can do
that; co-op already turns Water drags away) refuses the drag. It does not
move the pond's level.

**Ctrl during a drag.** 1.91's Ctrl handlers (`0x497f53` key down,
`0x497f72` key up) flip the mode only while the tool is idle (`+0x30`).
The port used to re-read the modifier on every drag move, so pressing or
releasing Ctrl mid-drag turned a paint into a removal or back. A drag
move in `sims-game` now keeps the mode its press chose.

**Malformed heights.** A height array that is present but short, or of
another stride, refuses a paint, as a malformed `Arry 10` already does. A
lot with no height array reads every corner as 0.

## Saved lots

`Saved::FORMAT`, `SNAPSHOT_FORMAT` and `PROTOCOL_VERSION` are unchanged.
`BuildHistory` is not saved.

Ponds painted before this change keep their lowered vertices and sloped
banks. The port does not level them on load:

- Removing such a pond works, since removal reads no heights.
- Extending one is refused wherever the drag meets the sloped bank,
  which is what 1.91 does for terrain shaped that way.
- To rebuild one, remove the pond, level the ground with the Terrain tool
  (which refuses vertices next to water), and paint again.

## API changes

- `WaterPlan`: `height_changes` and `grass_changes` removed; `reference`
  added.
- `BuildHistory::Water`: `height_changes` and `grass_changes` removed.
- New: `Lot::plan_water_drag`.
- `plan_water_edit` and `Lot::plan_water_edit` keep their signatures and
  take the reference of a press on `start_tile`.

## Residuals

- **Render preview overlay.** `validate_water_overlay` in
  `sims-render/src/build_preview/water.rs` still takes its level from the
  drag's lowest-corner tile, not the press reference. It can tint a tile
  the planner refuses, or the other way round. This is part of item 17 and
  outside this change.
- **Release point.** The port's `release_build` re-plans at the release
  tile before it commits; 1.91 commits the last validated preview. This
  predates this change and applies to every drag tool.
- **Pool and Ctrl.** The Pool drag may also re-read Ctrl mid-drag. It has
  not been checked against 1.91.

## Tests

The five tests named in #867 are in
`sims-vm/tests/integration/build_terrain_pool_roof/water_flatness.rs`:

- `a_sloped_tile_refuses_the_whole_water_drag`, wet tile and commit
  re-check included;
- `a_flat_tile_at_another_height_refuses_the_whole_water_drag`;
- `a_sloped_press_tile_refuses_the_water_drag`, including the zero
  reference outside the bounds;
- `water_removal_ignores_heights`;
- `a_second_water_paint_extends_the_first_pond`, pressed on the pond and
  pressed beside it.

`malformed_heights_refuse_a_water_paint_at_the_planner` covers a short
height array, one of another stride, and an absent one (which paints at
reference zero).

`a_water_paint_keeps_its_press_level_and_refuses_sloped_ground`
(`sims-game`) covers the press refusal and its sound, a drag running onto
a slope, and a drag whose ground rises under it. It fails if a move
re-reads the press tile instead of keeping the press's reference.
`ctrl_does_not_turn_a_water_drag_around` (`sims-game`) holds a paint and a
removal through a Ctrl change mid-drag. Both fail without their fixes.

The tests that asserted the basin now assert that the heights are
unchanged:

- `water_pond_paint_masks_guards_refund_and_undo_redo`, which checks
  `Arry 0` and the grass array after the preview, paint, removal, Undo
  and Redo;
- `painting_and_removing_a_pond_leave_the_ground_as_it_was`;
- the multi-stroke part of
  `round2_disconnected_pool_demolish_undo_multistroke_pond_fill_and_stale_mask_repair`;
- `pool_and_water_undo_and_redo_read_no_lock_or_bypass`;
- `the_pool_and_water_commits_refuse_a_walk_that_plans_differently`, which
  now uses a stale press reference in place of a pinned basin vertex.
