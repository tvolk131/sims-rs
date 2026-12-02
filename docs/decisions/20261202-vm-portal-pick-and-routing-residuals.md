# VM portal, pick and routing residuals

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/placement/{portal_walls.rs, find.rs}`, `placement.rs`
  - `crates/sims-vm/src/build/{commit.rs, history.rs, support.rs, walls.rs}`, `build.rs`
  - `crates/sims-vm/src/buy/{commit.rs, cursor.rs, held.rs, types.rs}`, `buy.rs`
  - `crates/sims-vm/src/pick.rs`, `crates/sims-vm/src/routing.rs`
  - `crates/sims-vm/tests/integration/build_terrain_pool_roof{.rs, /wall_refunds.rs}`
- **Amends:** the Residuals sections of
  `20261202-vm-build-door-and-portrait-residuals.md` (#673) and
  `20261202-render-formats-audio-residuals.md` (#677). This entry closes the
  portal place test, the plan-side take-off's word-46 tiles at commit, the
  pick-up callback and the untested paths of the first. It narrows the
  occupied-check and stale-plan items of the first. It closes the
  `pick.rs` bound the second left to `sims-vm`.

No public API is added or removed. `Saved::FORMAT` stays 18 and
`PROTOCOL_VERSION` stays 12. `crates/sims-game/tests/ratchet.txt` is
unchanged. No crate outside `sims-vm` changes. Every strict recording,
Scenario 1–4 and 3B hash, `wire_golden` and the 28 ratchet scenes stay
bit-exact.

All addresses are Complete Collection 1.91, read from the image at base
0x400000.

## Decision 1: the wall tool's sale takes the portal off and nothing else

The sale `0x496f84(tile, side, &cost)` works like this:

1. It turns the tile back by the view's rotation, then walks the tile's
   objects (`0x43f331`, `0x43f379`).
2. It takes the first object of type 8 whose wall rules stand against the
   side (`0x496ff1..0x49705a`, rule table `0x6f4670`).
3. It reads the object's value (`0x43219a`) and adds 80 % of it to the
   cost (`0x49707a..0x497099`, `0x6681ec`).
4. It records an undo entry (`0x48ba19(id, 3, 0, ..)` at `0x4970c5`).
5. It calls the object's take-off, virtual function `+0x50` with 1
   (`0x4970ee`), and returns.

There is no `USER_PICKUP`, no tile cursor, and no `CanPickUp` or
`CanDelete` test. Only demolition asks `CanDelete`, and the commit already
does that (`0x495128`).

**In the port.** `Interpreter::wall_sell` (`buy/commit.rs`) replaces the
build commit's use of Buy Mode's pick-up (`sell_held`, removed). It works
out the budget category (`0x487b09`, now `Interpreter::budget_category`),
captures the placement and calls `take_off`. It returns the Sell record at
price 0 together with the 80 % refund. `buy_sell` keeps Buy Mode's own path
(cancel, `can_delete`, refund mode, cursor removal), now inline.
`wall_tool_pick_up` and `buy::types::Sale` are gone; `buy_pick_up` always
runs `can_pick_up`.

The record keeps the object's occupied slots (`0x48ba19` → `0x48bb79`),
and its Undo puts them back (`0x48bda2`), so `wall_sell` no longer clears
the record's children. Redo of a Sell (`0x48be3c` → `0x48c0ea`) calls the
object's `UserPickup(1)` (`0x48c112`) with no `CanDelete` test, so
`buy_redo_purchase` no longer asks `can_delete` either.

Redo first redoes the record's slot occupants, each its own record made
at `0x48bb79` (`0x48be25..0x48be37`, results ignored), so
`buy_redo_purchase` picks each child still on the lot up before the
portal (`redo_sold_children`).

**Undo and Redo swap snapshots.** The tool copies the level's wall cells
when the drag begins (`0x494e7c..0x494ea1`). A demolition's successful
sale then sets the sold segment's style to 1 in that copy
(`0x4960dc` → `0x496158..0x49618e`, the rule's side folded onto the cell
that owns the segment). The group's other tiles keep the style they had.
Undo writes every snapshot cell that differs from the live one
(`0x493f2d..0x493f65`), and Redo does the same the other way
(`0x494168..0x4941a0`). The sale files its record by the tool's mode
(`[esi+0xe040] == 1` at `0x4970d2`):

| Mode | Record list | Undo | Redo |
|---|---|---|---|
| Building over (`0x4970e5` → `0x492f26`) | `+0xc` | put **before** the walls (`0x493e93` → `0x492f6e`); a refusal ends the undo | picked up **after** the walls (`0x494270` → `0x492fbc`); a refusal is ignored |
| Demolition (`0x4970e0` → `0x492f4a`) | `+0x18` | put **after** the walls (`0x494088` → `0x492f95`); a refusal is ignored | picked up **before** the walls (`0x4940ce` → `0x492fe0`); a refusal ends the redo |

Each walker stops at its first refusal (`0x492f89`, `0x492fb0`).

**In the port.** The commit patches the sold segments' styles in the
entry's `before` cells when the drag demolished (`build/commit.rs`).
`build_undo_entry` and `build_redo_entry` (`build/history.rs`) follow the
table:

1. Each builds the snapshot from the level as it stands, with the entry's
   cells laid over it.
2. Each writes the whole level.
3. Each records the swap back into the entry (`record_swap`): the entry's
   cells first, in their order, then any cell a put or take-off changed.

With no portal sold, the entry is unchanged, so every recording, scenario
and ratchet stays bit-exact. An entry demolished if it took a segment
away (`demolishes`).

A multi-tile window or door against a wall the demolition never reached,
which still holds the window's style, is not put back: its wall test
refuses (`0x46348b`) and the undo stands without it. That is the native
result.

**Tests** (`wall_refunds.rs`, synthetic):

- `a_wall_sale_takes_a_portal_off_without_its_user_pickup`. A two-tile
  window's type runs a `USER_PICKUP` tree that sets its data word 20 to 99.
  Buy Mode may not pick the window up (data word 43 = 0). As a control,
  undoing a Buy runs the tree. The build-over commit sells the window,
  leaves word 20 at 0 and asks no callback 12 (`Interpreter::asked`).
  After Undo, Redo of the entry runs the tree (word 20 = 99) although
  Buy Mode may not delete it.
- `a_wall_sale_sells_only_the_first_portal_on_the_tile`. Of two windows on
  `[3, 3]`, only the one at the head of the tile's list is sold.

## Decision 2: the portal place test `0x463314` is ported

The portal class's place test (vtable `+0x54`, the class made at
`0x440a99`, ctor `0x463050`) works like this:

1. A tile that is not the lead asks the lead's test at the lead's place
   (`0x463326..0x46337b`).
2. The lead runs the group's test (`0x422abb`).
3. Then, for each tile from the lead along the list (`0x4633b4`), if the
   tile has a definition word 46 (`0x4633e9..0x4633f5`), stands against a
   wall (`0x4633fd`, `0x4358c3`) and is on the lot's inner tiles
   (`0x46343e..0x463460`), it wants the wall's style at that side's lowest
   bit (`0x43517c`) to be plain 1 (`0x46346c`, `0x463480`). Otherwise it
   refuses with code 0x16 (`0x4634d0`).
4. Last, the place must be at a tile's centre, else code 3
   (`0x4634a9..0x4634c1`).

`UserTestPlace` (`0x435522`) calls the tile's `+0x54` at `0x4355b5`. The
multi-tile test (`0x422de4`) calls `0x435522` once per tile (`0x422e7b`).

**In the port.** `Interpreter::portal_place_test` (`portal_walls.rs`) does
steps 3 and 4 for every tile of the group, from the tile's place and its
offset. Every test path calls it after the group's own test passes:

- `test_place`'s group branch (`find.rs`);
- the collided test Snap uses (`place_test_collided`), since Snap asks the
  tile's own `+0x54` (`0x455200`);
- Buy Mode's ground test (`user_test_place_ground`, `held.rs`). For a
  portal tile it now runs the whole group test and then the wall test
  (`0x46338f` → `0x422abb`, then step 3), not the single-tile test.

Since step 1 sends every tile to the lead's test, asking it from any tile
gives the same answer.

**Tests:**

- `a_portal_group_fits_only_against_plain_walls`. Re-placing a sold
  two-tile window refuses while its second wall is at style 3. Once that
  wall is plain, the window goes back and its put gives both walls
  style 22.
- `undoing_a_wall_over_one_span_puts_the_whole_window_back`. Building over
  one span of a two-tile window sells the group. The take-off plains both
  walls, the undragged one too. Undo puts both tiles back where they stood
  and restores both walls to the saved style 3.

- `undoing_a_demolished_span_leaves_a_window_whose_other_wall_kept_its_style`.
  Demolishing one span of a two-tile window sells the group. Undo writes
  the demolished span plain and the other at its style 3. The window
  stays off the lot. Redo and Undo then swap the walls exactly.
- `undoing_a_demolished_span_puts_back_a_window_on_plain_walls`. With
  the other span already plain, Undo puts the window back at style 22.
  Redo picks it up against those walls, twice over.
- `undoing_a_wall_over_one_span_writes_back_the_other_spans_plain_wall`.
  Building over leaves the other span's plain wall unrecorded. Undo puts
  first and then writes the whole snapshot, so that wall stays plain.

Disabling the place test fails the first test of this decision. Dropping
the commit's snapshot patch fails both demolition tests. Skipping
`record_swap` fails the second.

## Decision 3: the plan's take-off is corrected at commit

The take-off `0x4634f2` loops from the lead (`+0x190`, else self) along the
next-tile link (`+0x18c`). It skips:

- a tile whose definition word 46 is 0 (`0x46355e..0x463569`, compared at
  `0x463564`);
- a tile with no wall side (`0x4358c3`);
- a tile off the lot's inner tiles (`0x4635a4..0x4635c4`).

It gives every other tile's wall plain style 1 (`0x4795c5` → `0x46328d`).
Only a group made as a portal has this take-off (`0x440a91`). A
one-tile door has an object's take-off (`0x433125`, vtable `0x666d34`),
which gives no wall back.

**In the port.** `plan_portal_take_off` now returns at once for an object in
no group. The plan has no definitions (`plan_wall_drag` has only the
`World`), so it still plains a word-46 = 0 tile. At commit,
`exact_portal_take_off` compares two sets of walls side-style by
side-style:

- the walls the plan wrote, which it replays from the plan's sales;
- the walls the live take-offs left.

Where they differ and the plan's after-cell holds the plan's value, the
commit writes the live value instead. The history records the corrected
cells, so Undo and Redo replay what the lot got.

**Tests:**

- `a_wall_sale_keeps_the_wall_of_a_tile_without_a_style`. With word 46 = 0,
  the preview shows the undragged span plain, but the commit keeps its
  style 3.
- `building_over_a_one_tile_door_keeps_its_neighbours_wall`. A door in no
  group gives its neighbour's wall nothing back, even with a next-tile link.
- `building_over_one_segment_of_a_wide_window_plans_both_walls_plain` now
  builds its window as a real group, with multipart offsets and parent.

## Decision 4: the occupied check `0x496cd6` runs on every segment

The build branch calls `0x496cd6(tile, dir)` for every segment of the drag,
new or existing (`0x49532a` → `0x495330`). It works like this:

1. It asks about the tile and its neighbour across the segment. The
   neighbour step `0x53bf2b` moves only for directions 1, 2, 4 and 8. For a
   diagonal (0x10, 0x20) it leaves the tile as it is, so only the own tile
   is asked (`0x496f0b..0x496f20`).
2. An object refuses when it is a person, is in use, or is in a group with a
   tile in use, unless its data word 34 is set (`0x496ea8..0x496eff`).

**In the port.** `cardinal_wall_occupied` becomes `wall_occupied` and
handles diagonals by asking only their own tile. The plan now asks it of an
existing diagonal too: the old `!is_diag` skip is gone. The plan and the
commit also ask it of a new diagonal, alongside the blocking-object test.
The commit asks it again, on the live lot, of each built-over segment it
sells under and keeps. It also asks that both tiles are still buildable
(`0x4887a4` at `0x496e0e` and `0x496e3a`, else code 1 at `0x496f4d`;
`wall_tiles_buildable`).

**Test:** `an_object_in_use_on_a_diagonal_wall_refuses_a_drag_over_it`. A
drag that extends an existing diagonal is refused while an object in use
stands on the diagonal's tile, and allowed when its word 34 is set.
Restoring the skip fails it.

## Decision 5: the pick's view bounds are verified

The scene keeps the view's tile bounds at `+0x70`/`+0x74` (x) and
`+0x78`/`+0x7c` (y). They are the least and greatest of the lot's four
corner tiles turned into the view by `0x434f58(rotation)`. The scene works
them out:

- when it is made (`0x478fef`, `0x479006`);
- when it turns (`0x4791a6`, `0x4791c9`);
- when the lot's size is set (`0x477f7a`).

The turn reflects on the 64-tile grid (table `0x6de86c`, m = 63; every entry
checked). The pick tests a view tile strictly between the bounds, for the
first tile at `0x4aa787` and for each step at `0x4aa940`. It turns each tile
back to the lot's with the rotation negated (`0x4aa7f5`).

**In the port.** `pick.rs` computes the bounds as the scene does
(`view_bounds`) and tests strictly inside them. The behaviour is unchanged:
`the_view_bounds_hold_the_inner_tiles` shows the check holds exactly the
tiles that turn back to the lot's inner tiles (1 to size − 2). It checks
lots of 64, 40 and 3 tiles in every rotation, over view tiles −1 to 64. It
also pins the 40-tile bounds in each rotation. The "unverified" note is
gone.

## Decision 6: message 0x106 stays unported (Dead)

There is one `push 0x106` in the image, at `0x4a557e`.

- **Sender.** It is in the handler `0x4a5325` of a developer cheat, index 6
  of the 17-entry table at `0x6c68d0` (help strings at `0x6c6914`). The
  table is registered by `0x4a52f5`, called from `0x4f774c`. The handler
  sends 0x106 only when each offset's absolute value (`0x636cbf`) is less
  than the lot's size less one (`0x4a554c..0x4a556d`). It then sends 0x83
  and 0x91.
- **The house's handler.** `0x4164ca` calls `0x46746d`, which resets every
  room with `+0x34` set (`0x467352(0)` → `0x4678b7`), clears the map at
  `+0x10` (`0x4670b4(0)`), and empties the planner rectangles at `+0x28`
  (`0x467436` → `0x468761`).
- **`cFixedWorld`'s handler.** `0x47b2c1` calls `0x47be21`. That forgets
  the routes and offsets every object (`0x444991`), then moves the terrain
  (`0x47c292`) and the other layers.

No tool, undo record, load or script sends it. This agrees with
`20261201-signal-parity-0x87-0x106-0x85.md` (Decision 2). `routing.rs` now
records the verified chain. *Nothing to port.*

## Residuals

- **Plan preview of word-46 = 0 tiles.** The plan still shows such a
  tile's wall plain, and a later segment of the same drag is priced from
  that planned style. Only the commit corrects it. A fix needs the plan to
  read definitions: `plan_wall_drag*` would take a `Program`, which
  changes `sims-game`.
- **Multi-level portal groups.** The plan's cells hold only the plan's
  level. A tile on another level gets its wall plained live by the
  take-off, but that write is not in the history's cells.
- **Commit re-checks.** The commit re-asks `0x496cd6` for segments it adds
  or sells under, but not for an existing segment the plan left alone. It
  does not look for a portal placed since the plan on a left-alone dragged
  segment either. Both need the plan to list its left-alone segments, and
  `WallPlan` cannot gain a field without changing `sims-game`, whose tests
  build it literally. Build Mode re-plans on every cursor move.
- **Refund of word-46 = 0 tiles.** The commit corrects such a tile's wall
  but still charges the plan's `net_cost`, which priced the wall as plain.
  Pricing it right needs the same definitions in the plan.
- **Buy Mode's test of other groups.** Only portal groups now run the
  whole group test in `user_test_place_ground`. Other multi-tile groups
  keep the per-tile test.
- **Redo of a record left off the lot.** A demolition Undo that could not
  put a portal back leaves its record unplaced, and Redo skips it. Native
  Redo would call `0x48c0ea` on the off-lot object (`0x4940ce`), and its
  result there was not derived.
- **Mixed plans.** An entry counts as a demolition when it takes any
  segment away. The planner's drags are either all build or all
  demolition. A caller-built plan that mixes the two files every sale as
  a demolition's.
- **Untested.** Co-op sending a build-over sale, as in #673. Snap's
  portal test: no fixture runs the Snap primitive on a portal group.
- **Verification.** Everything above is read from the disassembly and
  checked with synthetic fixtures. The stock lot's install-gated tests
  still pass. No capture covers a wall-tool sale.

## Roadmap

- **Closed:**
  - the wall-tool sale without `USER_PICKUP` (`0x4970ee`), with its
    first-match, two-tile Undo and Redo tests;
  - Undo and Redo as snapshot swaps, ordered by the sale's mode
    (`0x4970d2`, `0x493f2d`, `0x494168`), with Redo of slot occupants
    (`0x48be25`);
  - the portal place test (`0x463314`), on Snap and Buy Mode too;
  - the take-off's word-46 skip at commit (`0x463564`);
  - occupied checks on diagonals and built-over segments (`0x496cd6`);
  - the `pick.rs` view bounds (`0x4791a6`, `0x4aa787`);
  - message 0x106, confirmed dead.
- **Next:** give the wall plan the definitions (a `sims-game` change) so
  the preview, the pricing and the commit's left-alone segments follow
  `0x4634f2` and `0x496cd6` exactly.
