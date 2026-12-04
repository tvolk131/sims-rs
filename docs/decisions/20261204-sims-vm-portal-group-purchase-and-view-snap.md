# sims-vm: catalog doors and windows (`0x463050`), and the wall corner rounded in the view (`0x48b717`)

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/factory.rs` (the portal tile constructor)
  - `crates/sims-vm/src/build/geometry.rs`, `build.rs`, `lib.rs` (the
    view-space wall corner)
  - `crates/sims-vm/src/boot/build_mode.rs` (`Lot::snap_wall_corner`)
  - `crates/sims-vm/src/boot/buy_mode.rs` (a doc comment only)
  - `crates/sims-vm/tests/integration/build_terrain_pool_roof.rs` and
    its `portal_purchase.rs` (new), `wall_snap.rs` (new) and
    `wall_sale.rs` (a doc comment only)
  - `crates/sims-vm/tests/integration/coop.rs`
  - `crates/sims-vm/tests/interpreter/group_factory.rs`
  - this ADR
- **Follows:** the `0x463050` boundary and the snap tie-break residual
  of [the Wall press and sale slot tree](20261210-sims-vm-wall-upper-support-and-sell-slot-tree.md)
  (#808).

No other workspace crate changes, and `sims-game` builds and passes its
tests unchanged. The public API only grows: `snap_wall_corner_in_view`,
`snap_wall_corner_turned` and `Lot::snap_wall_corner` are new, and
`snap_wall_corner(fine, active)` keeps its signature and its behaviour.
`Saved::FORMAT` stays 18, `SNAPSHOT_FORMAT` 32, `PROTOCOL_VERSION` 12,
`ALBUM_FORMAT` 2 and `COOP_SNAPSHOT_VERSION` 3, and
`crates/sims-game/tests/ratchet.txt` is unchanged (28/28).

All addresses are Complete Collection 1.91, read from
`cache/harness-runtime/sims-image-00400000.bin` (base 0x400000).

## Summary

| Item | From | Status |
|---|---|---|
| The portal tile class (`0x44099b` → `0x463050`) | #808 boundary | **Ported**: the factory makes a type-8 tile with an empty route-cost list |
| The catalog door and window purchase (hover, rotate, hide, cancel, commit, Undo, Redo, save, sell) | #808 boundary | **Verified** on installed data, 1-, 2- and 3-wide; no other code change was needed |
| The place test (`0x463314`) and wall restyle (`0x463159`) | audit | **Match** `portal_place_test` and `portal_walls` |
| Co-op `BuyObject` of a door | audit | **Works**, Protocol 12 unchanged |
| View-space wall-corner rounding (`0x48b717`) | #808 residual | **Ported** as an additive API; the `sims-game` switch is below |

## 1. The portal tile class

### What 1.91 does

The group factory `0x44099b` makes each tile of a multi-tile group. At
`0x440a7e..0x440a95` it reads the tile's own definition word 9 (`+0x12`):

- **Type 8 (door or window):** it allocates `0x1b8` bytes and calls
  `0x463050`. That runs the ordinary tile constructor `0x4227b3`, zeroes
  the route-cost vector at `+0x1ac` and installs vtable `0x667480`.
- **Any other type:** the ordinary tile (`0x4227b3`, `0x1ac` bytes,
  vtable `0x666c20`).

The two vtables differ only in these slots:

| Slot | Portal (`0x667480`) | What it does |
|---|---|---|
| `+0x10` | `0x463080` → `0x46309c` | destructor; also frees `+0x1ac` |
| `+0x18`, `+0x30` | `0x4640c7`, `0x463f4c` | drawing and debug output only |
| `+0x3c` | `0x4630d4` | `jmp 0x422872`, the same as an ordinary tile |
| `+0x44` | `0x4640ea` | `0x4232f5`, then `0x463159(1)` for a file older than version `0x34` |
| `+0x50` | `0x4634f2` | take-off: the walls get the plain style back |
| `+0x54` | `0x463314` | place test |
| `+0x58` | `0x4630d9` | put: the walls get the tiles' styles |
| `+0x7c` | `0x463760` | load: reads the vector's count from version `0xf` on, and its costs from `0x26` on (zeroed before) |
| `+0x80` | `0x46375a` | the class tag |

### What the port does

`construct_tile` in `factory.rs` no longer refuses a type-8 tile. It
makes the tile as an ordinary one and sets `portal: Some(Vec::new())`,
the empty `+0x1ac` vector, exactly when the tile's own word 9 is 8. A
type-8 object made outside a group is still refused, as before.

The other slots were already ported for doors and windows picked up
from a wall:

- the take-off, put and place test are `portal_walls` and
  `portal_place_test` (`placement/portal_walls.rs`);
- the load restores the saved list (`Object::portal`, `objects.rs`);
- the `+0x3c` slot is the ordinary tile's.

### Audit: `0x463314` (place test)

1. A tile other than the lead calls the lead's `+0x54` at the lead's
   turned place (`0x463326..0x46337b`).
2. The lead runs the group's own test `0x422abb` first (`0x46338f`).
3. It walks the parts from the lead along `+0x18c` (`0x4633b4`). A part
   with a word 46 (`+0x5c`, `0x4633e9`) and a wall side (`0x4358c3`,
   `0x4633fd`) gives:
   - the tile `pos >> 4` plus the part's offset (`+0x1a0`, `+0x1a4`),
     and the level plus `+0x1a8` (`0x46340d..0x463443`);
   - only an inner tile, 1 to size − 2, is checked (`0x46343e..0x463460`);
   - the cell's slot for that side (`0x43517c`) must have style 1, else
     code `0x16` (`0x4634d0`).
4. The place must be a tile centre (`x & 0xf8 | 8`, `y & !0xf | 8`),
   else code 3 (`0x4634a9..0x4634bf`).

`portal_place_test` does each of these steps in the same order.
`wall_side` is `0x4358c3`: bits `+0x64 & 5` choose 2 or 8, and the
facing `+0x4c` turns it through the table at `0x6f4670`.

### Audit: `0x463159` (wall restyle)

It walks the group from the lead (`+0x190`, or the tile itself) along
`+0x18c`. It skips a part with no word 46 or no wall side, and a tile
outside the inner box. It reads the cell (`0x4795c5`) and sets the style
per side bit (`0x46328d`; six slots through `0x4632c5`, and
`|= 0x10` at `+0x28`). Then it writes the cell back (`0x4797e2`).
`portal_walls` and `set_wall_style` do the same.

### Audit: the Buy cursor

A catalog door or window arms through `Lot::buy_start_from(guid,
CatalogSource::Build, ..)`. Because the factory now builds it, the
existing code covers every step and none needed a change:

- **Arm:** every tile starts off the lot, the price is the catalog
  price, and every tile's route-cost list is `Some([])`.
- **Move (`buy_move`):** puts the group where it fits, which styles the
  walls (`0x4630d9`). A wall object may be auto-turned to face the wall
  (`0x48736b`), so the facing is the held object's `data[1]`.
- **Hide, rotate (`buy_rotate`) and cancel (`buy_cancel`):** take the
  group off, which restores the plain walls (`0x4634f2`). Cancel deletes
  every tile and leaves funds and the Undo stack unchanged.
- **Commit:** charges the price under budget category 7, architecture,
  because the master is on a Build list (`0x487b09`). It pushes one
  Undo record for the lead.
- **Undo and Redo:** take the group off and put it back. Undo gives the
  price back.
- **A new purchase (`buy_purge_detached`, `collect_buy_ids`):** deletes
  every tile of an undone group, starting from the lead.
- **Sale:** the Hand Tool sale refunds 80% (`SellRefund::Scaled`). The
  record keeps the unscaled value (`0x487e85`), so the sale's Undo
  charges the full value (`0x48bd45`) and its Redo refunds it
  (`0x48be4b`), as #808 documented.

### Co-op

`BuyBuildEdit::BuyObject` arms through `buy_start` (the Buy catalog
source) while the issuer is in Buy Mode. A door GUID used to fault in
the factory; now every peer builds the same portal tiles, styles the
same walls and charges the same funds. Nothing changes on the wire, and
`PROTOCOL_VERSION` stays 12.

### Tests

`build_terrain_pool_roof/portal_purchase.rs` (these need `SIMS_INSTALL`;
they use the Goths' house in Build Mode):

- `a_catalog_door_is_bought_placed_turned_undone_redone_saved_and_sold`
  (1-wide door, 2 tiles)
- `a_catalog_window_is_bought_placed_turned_undone_redone_saved_and_sold`
  (1-wide window)
- `wide_catalog_windows_are_bought_placed_turned_undone_redone_saved_and_sold`
  (4 and 6 tiles)
- `a_wide_catalog_door_is_bought_on_a_new_wall` (a 4-tile door on a wall
  built by the test: no stretch of wall in the furnished house is clear)
- `a_catalog_door_fits_only_against_a_plain_wall` (refused over a
  window, and in the garden)
- `a_catalog_door_refuses_a_wall_whose_style_is_not_plain` (`0x463314`'s
  own check: at a spot where the door fits, only the style words its put
  wrote, cell bytes 2..6, are set beforehand, and the same spot refuses)
- `a_new_purchase_deletes_every_tile_of_an_undone_door`
- `the_lot_snaps_a_wall_corner_in_its_view`

Each lifecycle test checks: the walls styled on hover and plain after
hide, rotate and cancel; funds and architecture spending on commit;
Undo and Redo of the walls, funds and group positions; a `Saved`
encode, decode and restore into a new lot with equal walls, group and
funds; then, on both lots, the sale's refund, plain walls, and the
sale's Undo.

Synthetic tests:

- `group_factory.rs`: `a_door_or_window_tile_is_made_with_an_empty_route_cost_list`
  (all type 8, a mixed group, and a refused ungrouped type 8).
- `coop.rs`: `coop_buys_a_catalog_door_as_portal_tiles_on_every_peer`
  (host and guest fingerprints, world hashes, walls and funds agree).

### Wave 20: arming from the Build list in `sims-game`

No `sims-game` change is needed to arm a door or window.
`select_build_item` already sets `buy_selected = Some(guid)` for a
`BuildItemId::Object`, and `catalog_source()` returns
`CatalogSource::Build` in Build Mode. So the existing
`buy_start_from(.., CatalogSource::Build, ..)` call arms the group, and
hover, rotate and click go through the same Buy cursor as a Buy Mode
object. Before this change that call failed with `Unsupported`.

Wave 20 should test that path end to end in `sims-game`: select a door
from the Doors list, hover a plain wall, click, and check the funds and
the cutout.

## 2. The wall corner rounded in the view (`0x48b717`)

### What 1.91 does

The Wall tool press (`0x48af6f`) and hover round the cursor in **view**
space, before the view is turned back to the lot:

1. `0x48b717` takes the view's fine point and adds 16 to `y`, then `x`,
   when `frac = v * 0.0625 - (v >> 4) >= 0.5`.
2. `0x485f6d` sets `(v & !7) | 8`, and the press takes `>> 4`
   (`0x48aff6..0x48b012`).
3. `0x496cd6` bounds-checks the view tile (`+0x70..+0x7c`), and
   `0x4887a4` turns it through `0x434f58` (table `0x6de86c`, `m = 63`,
   rotation `(-rot) & 3`).

For a corner, the view → lot turn is:

| Rotation | Lot corner |
|---|---|
| 0 | `(vx, vy)` |
| 1 | `(vy, 64 - vx)` |
| 2 | `(64 - vx, 64 - vy)` |
| 3 | `(64 - vy, vx)` |

### Why `snap_wall_corner` differs

`sims-render` gives the lot's fine point (`1024 - v` on a reflected
axis), and `snap_wall_corner(fine, active)` rounds that lot point. On an
exact half-tile tie on a reflected axis, 1.91 rounds the view point up,
which is lot − 1, while the lot rounding rounds up to lot + 1. Away from
a tie the two always agree.

Example at rotation 1: the lot point `[128, 136]` is view `[888, 128]`.
1.91 gives the corner `[8, 8]`, and `snap_wall_corner` gives `[8, 9]`.

### The new API

- `sims_vm::snap_wall_corner_in_view(view_fine, active, rotation)`:
  rounds the view point as `0x48b717` and `0x485f6d` do, turns the corner
  to the lot, and clamps to `[1, active - 1]` as `snap_wall_corner`
  does.
- `sims_vm::snap_wall_corner_turned(fine, active, rotation)`: takes a
  lot fine point as `sims-render` gives it, turns it into the view
  (`1024 - v`), and calls the above.
- `Lot::snap_wall_corner(fine)`: the same, with the lot's own size and
  view rotation.

`snap_wall_corner(fine, active)` is kept unchanged.

`wall_snap.rs` checks it:

- the rotation-1 example above;
- every view point in a range around a corner, at all 4 rotations,
  against a floating-point model of `0x48b717`;
- that the lot and view rounding differ exactly on a reflected-axis
  tie;
- the clamp at the lot's edge;
- that a point however far off the lot snaps to its own edge (the
  rounding and the turn saturate instead of wrapping).

### Wave 20: the one-line `sims-game` switch

At each of the Wall tool's three rounding sites in
`crates/sims-game/src/game/build_mode.rs` (the drag, the hover and the
press), replace:

```rust
let corner = sims_vm::snap_wall_corner(fine, active);
```

with:

```rust
let corner = sims_vm::snap_wall_corner_turned(fine, active, self.lot.view_rotation());
```

This keeps `sims-game`'s own `active` (`self.lot_shape.size`).
`self.lot.snap_wall_corner(fine)` gives the same corner when the lot
shape's size equals the world's size, which it does for a loaded lot.

The terrain tools' call in `build_helpers.rs` (`terrain_coord_for_mode`)
is out of scope: this change did not audit how the terrain tools round.

## Residuals

- **Mixed groups.** The factory now decides per tile, as `0x440a91`
  does. `is_portal_group`, which gates the wall restyle and the place
  test, still reads the group master's type. A group whose tiles mix
  type 8 with other types, or whose tiles all disagree with the master's
  type (say all type 8 under a type-4 master), could differ from 1.91. A review scan of the
  installed data's 117 door and window groups found none mixed, so this
  only matters for custom content.
- **Co-op `move_objects`.** #808 masked `move_objects` for co-op only in
  `buy_sell`. The other Buy entry points (`buy_start_from`, `buy_move`,
  `buy_turn`, `buy_rotate`, `buy_hide`, `buy_recheck`, `buy_put_if_fits`,
  `buy_commit`) still pass `self.move_objects`. This change doesn't
  touch them.
- **Co-op Build Mode purchase.** `BuyObject` requires the issuer in Buy
  Mode. Buying a door from the Build list in co-op therefore still needs
  a decision: allow `BuyObject` in Build Mode, or add a Build edit. That
  is a semantics choice for a later wave; no wire change is needed now.
