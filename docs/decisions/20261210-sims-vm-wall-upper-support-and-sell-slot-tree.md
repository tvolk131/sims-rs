# sims-vm: the Wall press's upper-floor support, and a sale keeps its slot tree

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/build/support.rs`, `build.rs`, `lib.rs` (the
    Wall press query)
  - `crates/sims-vm/src/boot/build_mode.rs` (`Lot::wall_press`)
  - `crates/sims-vm/src/boot/buy_mode.rs` (`Lot::buy_sell` asks
    `CanDelete` as `Lot::can_delete` does)
  - `crates/sims-vm/src/buy/{commit.rs, rules.rs}` (the sale's slot
    tree and `CanDelete` under the placement bypass)
  - `crates/sims-vm/tests/integration/build_terrain_pool_roof.rs` and
    its `wall_press.rs` (new), `buy_history.rs` and `wall_sale.rs`
  - `crates/sims-vm/src/buy/tests.rs` (the bypass's unit test)
  - this ADR
- **Follows:** the Wall press boundary of
  [Wave 17](20261204-sims-game-wave17-portrait-cells-held-bones-wall-sale.md)
  (#802), and the `0x43544c` divergence that
  [the catalog splice](20261209-sims-vm-catalog-splice-wiring.md) (#801)
  kept documented. This entry replaces that section of #801.

No other workspace crate changes, and `sims-game` builds unchanged. The
public API only grows: `WallPress`, `wall_press_at` and `Lot::wall_press`
are new, and `Interpreter::delete_check`, `Interpreter::buy_sell` and
`Interpreter::sell_wall_object` keep their signatures.
`Saved::FORMAT` stays 18, `SNAPSHOT_FORMAT` 32, `PROTOCOL_VERSION` 12,
`ALBUM_FORMAT` 2 and `COOP_SNAPSHOT_VERSION` 3, and
`crates/sims-game/tests/ratchet.txt` is unchanged (28/28).

All addresses are Complete Collection 1.91, read from
`cache/harness-runtime/sims-image-00400000.bin` (base 0x400000).

## Summary

| Item | From | Status |
|---|---|---|
| The Wall press's upper-floor support (`0x48b041..`, `0x496cd6`) | #802 boundary | **Ported** as a `sims-vm` query; `sims-game` hook below |
| A Hand Tool sale keeps its slot tree (`0x48ba19` → `0x48bb79`) | #801 | **Ported**, with Undo, Redo and refusal tests |
| `CanDelete` passes occupied slots under the placement bypass (`0x43544c`) | #797 §2.5, #801 | **Ported** |
| The portal group's constructor (`0x463050`) | #797 residual | **Boundary**, documented below |

## 1. The Wall press's upper-floor support

### What 1.91 does

`cNewWallTool`'s press (`0x48af6f`) first tests the press tile's inner
edge and lock (`0x48af8b..0x48afc4`). A refusal there shows message 1;
#802 ported that as `sims-game`'s `wall_press_open`. Then:

1. It snaps the point to a corner (`0x48b717`, `snap_wall_corner`) and
   makes the corner's tile in the view: x and y shifted down by 4, the
   level from `0x49295d` (`0x48b000..0x48b012`).
2. It reads the mode (`0x48b65b`, stored at `+0x6c`): 2 when Shift is held
   (`GetKeyState(0x10)`), whether or not Control is; otherwise 1 when
   Control is held (`0x11`); otherwise 0.
3. If the tool has no cursor object (`+0x5c` null), it goes straight to
   the drag (`0x48b027` → `0x48b17a`).
4. It calls `0x496cd6(tile, 0)`. With direction 0 that is only the inner
   edge, against the scene's view bounds `+0x70..+0x7c` each narrowed by
   one (`0x496cf1..0x496d2c`), and `0x4887a4` (`0x496d4c`). `0x4887a4`
   turns the view tile back to the lot (`0x434f58` by `-[+0x84] & 3`),
   returns 1 under the placement bypass (`0x4887bc`), and otherwise
   returns whether `Arry 8`'s bit `0x20` is clear. A failure sets the
   cursor's `+0xe064` to 1 if it was 0 (`0x496f5c..0x496f6b`).
5. **The own tile fails** (`0x48b1d3`): if the level is above 1, the mode
   is not 1, and the own tile's flags on that level lack bit 0
   (`0x489260`: `[scene + level * 4 + 0x30]`, so `Arry 8` on level 1 and
   `Arry 108` on level 2), the press shows message `0x20` and plays the
   tool's limited `UI_error` (`0x48b209` → `0x4863ba`, `0x492a72`).
   Otherwise it ends silently (`0x48b22d`), with no drag.
6. **The own tile passes.** On a level above 1, with the mode not 1, the
   loop at `0x48b055..0x48b140` walks four offsets from table `0x6e486c`
   (3-byte entries) at indices 8, 0, 4 and 2: (0, 0), (0, -1), (-1, -1)
   and (-1, 0) from the view tile (`0x461706`). A tile counts as
   unsupported when it is outside the inner edge, fails `0x4887a4`, or
   lacks bit 0 of `0x489260`. If all four are unsupported (`0x48b128`),
   the press takes the message `0x20` refusal.
7. Otherwise the drag starts (`0x48b146`). The drag tool's press sound
   plays unless the mode is 1 (`0x48b1a4..0x48b1cc`).

### What the port does now

`sims_vm::wall_press_at(world, corner, level, rotation, demolish,
move_objects) -> WallPress` is steps 4 to 7, in the lot's frame:

- The view bounds narrowed by one are the lot's `1..=size - 2` at every
  rotation: the scene's bounds are the lot's four corners turned into
  the view (`pick.rs`'s `view_bounds`), and the turn maps that box onto
  itself.
- The view tile of a lot corner `(cx, cy)`, turned back, is the corner's
  *own* tile: `(cx, cy)` at rotation 0, `(cx, cy - 1)` at 1,
  `(cx - 1, cy - 1)` at 2 and `(cx - 1, cy)` at 3. This follows
  `turn_tile_back` with the corner's vertex reflected on the 64-tile
  grid (vertex `v` → `64 - v`).
- The four offsets around the view tile are the same four lot tiles at
  any rotation: `(cx - 1, cy - 1)`, `(cx, cy - 1)`, `(cx - 1, cy)` and
  `(cx, cy)`. Only the count matters, so their order does not.
- `0x4887a4` is `!is_locked_tile` unless `move_objects` is set. It has no
  road test (as #802 noted).
- `0x489260`'s bit 0 on level 2 is `has_upper_support`, the test the
  wall drag already asks of an upper floor tile: `Arry 108` bit 0, or,
  without that array, an indoor ground-floor room below.
- `WallPress` is `Drag` (step 7), `Unsupported` (message `0x20` and the
  limited `UI_error`) or `Ignored` (step 5's silent end).

`Lot::wall_press(corner, level, demolish)` asks the same of the lot, in
its view rotation (`Lot::set_view_rotation`, which `sims-game` keeps in
step with the camera) and with its bypass. Under co-op the bypass is off,
as for the Buy Mode checks.

Not modeled: step 3's skip, since the port's tool always has its cursor
(1.91's is null only if `"Wall Cursor"` could not be made, `0x48b68b`);
and the cursor's `+0xe064` flag. The port has no message line, so neither
message 1 nor `0x20` is shown, as for the other tools.

### Tests (`build_terrain_pool_roof/wall_press.rs`)

On a 16-tile synthetic lot:

- On the ground floor, and for a demolition on any floor, only the own
  tile is asked. At corner `[15, 15]` only rotation 2 is open (own tile
  `[14, 14]`), and at `[1, 1]` only rotation 0. A closed own tile is
  `Ignored`.
- A locked own tile is `Ignored`; the bypass skips the lock, not the edge.
  A locked tile next to it changes nothing on the ground floor.
- Upstairs, with no floor below any of the four tiles, a build is
  `Unsupported` at every rotation, bypass or not; a demolition and a
  ground-floor press are `Drag`. A floor below any one of the four, own
  tile or not, is enough. A floor elsewhere does not count.
- A floored tile counts only while it is open: a locked one counts only
  with the bypass, and one outside the edge never does.
- A closed own tile upstairs is `Unsupported` without a floor below it
  and `Ignored` with one, for both an edge tile and a locked tile.

Installed (Goth `House05`): `Lot::wall_press` equals `wall_press_at` at
every corner, rotation, level and bypass. Upstairs the lot has both
`Drag` and `Unsupported` corners, and never an `Unsupported` demolition
or ground-floor press.

### The `sims-game` Wave 19 hook

In `game/build_mode.rs`, `press_build`'s `Some(BuildTool::Wall)` branch,
after `wall_press_open` passes and the corner is snapped:

```rust
let corner = sims_vm::snap_wall_corner(fine, active);
let mode = self.current_wall_drag_mode();
// `0x48b65b` is 1 only for Control without Shift.
match self.lot.wall_press(corner, level, mode == WallDragMode::Demolish) {
    sims_vm::WallPress::Drag => {}
    sims_vm::WallPress::Unsupported => {
        self.play_limited(Tool::Wall, Limited::Error);
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        return Outcome::redraw();
    }
    sims_vm::WallPress::Ignored => return Outcome::redraw(),
}
```

`snap_wall_corner` is the corner the drag already uses, so the press asks
the drag's own corner. It differs from 1.91 in one case, which predates
this entry: `0x48b717` rounds the *view* point (`+16` when the fraction
is at least half, `0x48b74c`, `0x48b75b`), and the port rounds the lot
point. On an axis the view rotation reflects, an exact half-tile tie
then rounds the other way. At rotation 1, lot fine `[128, 136]` is view
`[888, 128]`, which 1.91 snaps to lot corner `[8, 8]` and the port to
`[8, 9]`. Rounding in the view belongs to the drag's snap, for the press
and the drag alike, not to this query.

Then the cursor move and the drag go on as now. `level` is the branch's
camera level, already clamped to 1..=2. The hook belongs in co-op too:
1.91 has no co-op, and its tool always has its cursor. A test would sit
next to `game::tests::ui_sounds::the_wall_press_refuses_the_lot_edge_and_a_locked_tile`:
an upstairs press over open ground plays `UI_error` and starts no drag,
and one over the house starts the drag.

Found while reading `0x48b65b`, for the same hook: the press sound plays
unless the mode is 1 (`0x48b1a4`), so a Shift+Control press
(`WallDragMode::RoomBoxDemolish`, mode 2 in 1.91) plays it. `press_build`
skips it for every `is_demolish()` mode. The fix is the same comparison,
`mode != WallDragMode::Demolish`.

## 2. A Hand Tool sale keeps its slot tree, and `CanDelete` under the bypass

### What 1.91 does

- **The pickup.** The Hand Tool's pickup makes its record through
  `0x487075` → `0x48ba19(id, kind 0, price, tool)`. That makes a child
  record for each object in the picked-up object's slots, recursively
  (`0x48bb79`).
- **The sale** (`0x487e18`) asks `CanDelete` (virtual `+0x70`:
  `0x423135` for a group, `0x435440` for one tile). Under the placement
  bypass `0x435440` returns 1 at once (`0x43544c`; the full listing is in
  #801's entry). It reads the value (`0x43219a`, the sold object's own,
  kept in the record's `+0x24`) and takes the cursor off. The finish
  (`0x487105`) sets kind 3, a sale, on the record and its child records
  recursively (`0x48bcc2(3)`), and pushes it (`0x493259`). So the sale's
  record is the pickup's, slot tree included.
- **Undo** (`0x48bd21`, kind 3) puts the record's own object back
  (`0x48bd45` → `0x48c053` → `0x48bfab`) and, if that passed, charges
  the value back (`0x48bdbd`). Then it undoes each child record on its
  own (`0x48bd95..0x48bda8`, virtual `+0x1c`), whatever the object's
  result, and ignores the children's results. A child record is the same
  record type with price 0, so its Undo is the same `0x48c053`: on a
  refusal `0x48bfab` has already picked the occupant up (`0x48bfcb`) and
  `0x48c0ea` picks it up again, so it stays off the lot. Its own
  children follow either way.
- **The records name objects through the Undo object registry**
  (`0x6e57e0`; `0x48c144`, `0x48c17c`). An object deleted since is made
  again from its GUID (`0x440b2d`) and refused unless it gets the
  recorded ID (`0x48c09a`).
- **Redo** redoes the child records first (`0x48be25..0x48be37`), then
  the object's (`0x48c0ea`, `UserPickup(1)` at `0x48c112`), with no
  `CanDelete`. A child whose object is gone is skipped (`0x48c103`).

So with the bypass on, 1.91 sells an object whose slots hold objects. They
go off the lot in their slots with it, only the sold object's value is
refunded, and Undo puts the tree back, each occupant that still fits.

### What the port does now

- `Interpreter::buy_sell` keeps `cursor.origin`'s children, the pickup's
  slot tree (`capture_placement`). It used to clear them, since
  `can_delete` had found the slots empty. Without the bypass that is
  still what `CanDelete` finds, so the tree is the sold object alone
  unless the slots emptied while it was held. 1.91 keeps the children's
  records then too.
- `Interpreter::delete_check` takes the early return. With `move_objects`
  set it no longer refuses a part with occupied slots. It already passed
  the pickup and delete-flag checks under the bypass. The port's
  reserved guard still comes first and still refuses.
- A sale's Undo (`buy_undo_purchase`, `Sell`) restores the record's own
  object alone, charges the price, then undoes each child with
  `undo_sold_children`, ignoring the results. A refused child is picked
  up again and stays off the lot. A child that fails the place's own
  guard (level, lot, bounds) is picked up, turned and picked up again,
  as `0x48bfcb`, `0x48bfce..0x48bfed` and `0x48c0ea` do. Before,
  `restore_placement` restored the tree whole or not at all: one refused
  occupant rolled the parent back and Undo returned false, which drops
  the Buy Undo stack.
- When the record's own object is refused, 1.91 still runs the child
  loop (`0x48bd4f` → `0x48bd92` → `0x48bd95`) and then reports the
  failure. The port returns false at once. `Lot::buy_undo` then keeps
  the world from before the Undo and drops the history, as it always
  has for a refused Undo, so the children's attempts would be thrown
  away with the rest.
- A record names objects by ID; the port has no Undo object registry.
  `undo_sold_children` and `redo_sold_children` take an object at a
  child's ID with another GUID as a deleted occupant whose ID was taken
  again, and leave it alone: 1.91 would make the occupant again, fail to
  get the ID, and refuse. A missing child is made again from its GUID
  (`try_create`: a factory that makes nothing is that child's refusal,
  `0x48c08e..0x48c091`, and the walk goes on) and kept only at its own
  ID; the port deletes a stray made at another ID, where 1.91 leaves it
  registered. `buy_purge_detached` deletes a child only while its ID
  holds its GUID, as `0x48c23a..0x48c258` deletes only what the registry
  entry still points to. An object of the same GUID at a reused ID
  cannot be told apart.
- `redo_sold_children` picks up each child it finds, on the lot or not
  (`0x48c103..0x48c112`), so an occupant an Undo left off the lot runs
  its pickup again too. It used to skip one off the lot.
- Move's Undo and Redo, a Buy's Redo and the snap-back still restore a
  slot tree whole or not at all. That predates this entry and is left
  alone (1.91's Move records hold child records too).
- The take-off is recursive (`take_off_one` moves the slot tree).
  `redo_sold_children` already redid the children first; the wall sale
  needed it. The purge (`buy_purge_detached`) and the keep sets
  (`collect_buy_ids`) already walk a record's children.

`delete_check` is shared, as `CanDelete` is in 1.91, so the early return
reaches each of its callers:

- the Hand Tool's sale (`Lot::buy_sell`);
- the door and window tools' Control-click sale (`sell_wall_object`),
  whose record already kept the slot tree;
- the Buy Mode availability queries (`Lot::can_delete`,
  `Lot::delete_check`).

The lockstep interpreter never has the bypass on
(`permission_interpreter`, `coop/`), so co-op is unchanged. `Lot::buy_sell`
used the lot's own flag, so on an attached lot it could sell what
`Lot::can_delete` and lockstep `SellObject` refuse. It now masks the flag
the same way. (The wall sale already refuses on an attached lot.)

**Boundary: the Build tools' own `CanDelete`.** The wall drag asks each
portal on a demolished segment's tile for `CanDelete`
(`0x49511f..0x49512d` → `0x423122` → `0x435440`). The port does this
twice. The planner uses its own copy, `portal_group_cannot_delete` in
`build/support.rs`. The commit (`build/commit.rs`) calls `can_delete`
on an interpreter that is never given the bypass, as no Build Mode
interpreter in `boot/build_mode.rs` is. Neither takes `0x43544c`. Nor
does the Build tools' lock test: the planners call `is_buildable_tile`,
which always tests the lock, where `0x4887a4` returns 1 under the
bypass. Making the Build tools follow the bypass is a change to the
planners' inputs (`plan_wall_drag*` and the floor, pool, water and
terrain planners take none), not part of this one.

### Tests

- `buy_history.rs`, installed (Goth `House05`, after 60 updates):
  - **The bypass sells an occupied object, and Undo puts its occupant
    back.** The first object that holds a one-tile object in a slot and
    may be picked up is 116, holding 120. Without the bypass the sale
    refuses and the world is unchanged. With it:
    - the pickup's origin has one child;
    - the sale takes both off the lot, the occupant still in its slot;
    - the funds rise by the object's own refund;
    - Undo, Redo, Undo, Redo and Undo each put back or take off both, and
      the funds follow. After each Redo the slot is empty and the
      occupant out of it: its record was redone first.
    With the bypass then turned off, Redo and Undo still replay the
    record. The lot saves; sold again by Redo it saves, and Live Mode
    then deletes both objects with the history.
  - **An Undo whose occupant is refused puts the object back alone.**
    The record's child names level 3. Undo returns true, puts the
    object back and charges the price; the occupant stays off the lot,
    out of the slot. Redo sells the object again and leaves the occupant
    where it is.
  - **An attached lot sells no occupied object** with the local bypass
    on: `Lot::can_delete` and `Lot::buy_sell` both refuse.
- `wall_sale.rs`, synthetic (`occupied_window`, a window holding object
  201 in its one container slot):
  - **Not sold without the bypass.** It replaces
    `an_occupied_window_is_not_sold`, which also pinned the bypass case.
  - **Sold with the bypass.** The refund is the window's value alone.
    The record keeps the occupant in container slot 0, and all three
    objects go off the lot, the occupant still in its slot.
  - **A refused occupant stays off the lot when the window goes back.**
    The synthetic occupant never fits the slot. Undo puts the window
    back and charges its price; the occupant stays off the lot. Redo
    sells the window again.
  - **An occupant ID taken by another object is left alone.** 201 is
    deleted out of the slot and an object with another GUID takes its
    ID: Undo and Redo move the window and leave that object as it was,
    and dropping the history deletes the window but not that object.
- `buy/tests.rs`: `bypass_flag_is_off_by_default_and_passes_pickup_at_once`
  pinned the old divergence (an occupied surface refused under the
  bypass). It now expects the delete check to pass.
- The existing
  `redoing_a_sale_takes_an_unrecorded_occupant_off_with_its_container`
  (#689) and the Goth wall-sale tests pass unchanged.

No installed door or window holds an object in a slot, and no ratchet
scene turns the bypass on, so the ratchet does not move.

## 3. The portal group's constructor (`0x463050`): boundary

`0x463050` is small. It calls the group tile's constructor (`0x4227b3`,
which the port has as `construct_tile`) and zeroes the three words at
`+0x1ac`. Those are a vector, freed by the destructor `0x46309c` through
`0x527c7a`: the portal's route costs, the port's `Object::portal`. Then
it sets the portal vtable `0x667480`. Its put (`0x4630d9`) and take-off
(`0x4634f2`) the port already follows through `is_portal_group`.
Porting the constructor alone would mean:

- in `factory.rs`'s `build_inner`, dropping the type-8 refusal for a
  group's tile;
- starting that tile with `portal: Some(Vec::new())`.

The object record already carries `portal`, so no format moves.

A trial on the Goth lot (not kept) showed that this alone opens the
catalog door and window purchase:

- `Lot::buy_start_from` on a window group's master, from the Build
  list, arms the cursor and the held group;
- `buy_move` then finds valid places along the house's walls.

That makes the whole catalog door and window path reachable from
`sims-game`. Each step of it needs its own check against 1.91: the held
group's wall placement test (`0x463314`), the commit's wall styles
(`0x463159`), the price and refund, Undo and Redo of a bought portal,
and the Build list's arming in `sims-game`. So it is left to its own
change, with those tests. Until then the factory's refusal stands, and
the Door and Window tools can hold only a door or window picked up from
a wall.

## What would reopen this

- The `sims-game` Wave 19 hook above: the Wall press's support refusal,
  and the press sound for Shift+Control.
- The wall snap rounding in the view (`0x48b717`), for the press and the
  drag alike.
- An Undo object registry in the port, which would let records tell a
  reused ID apart, and Move's Undo restoring each occupant on its own.
- The Build tools following the placement bypass (their `CanDelete`
  copy and their lock test).
- Porting `0x463050` together with the catalog door and window purchase.
