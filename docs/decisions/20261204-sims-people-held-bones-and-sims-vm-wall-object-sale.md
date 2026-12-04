# `sims-people` Held Bones and the `sims-vm` Wall Object Sale

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-people/src/person.rs`: `Player::pose_held`, which samples
    the layers over the bones a skin holds. `pose_with_layer_interpolation`
    now goes through the same sampling, starting from a rest pose.
  - `crates/sims-people/src/lot/held.rs` (new): `HeldBones`, the bones each
    person's skin holds, and when a skin starts again at rest.
  - `crates/sims-people/src/lot/posing.rs`, `lot.rs`, `lot/cast.rs`:
    `People::set_hold_bones` / `People::hold_bones`, off by default, and
    `People::posed_leaving_held_bones`.
  - `crates/sims-vm/src/pick.rs`: `PickFor`, the sprite pick's third
    argument; `PickPoint`, where it looks; and `Lot::sprite_pick_for`.
    `Lot::sprite_pick` is `sprite_pick_for(PickFor::Pointer, …)`,
    unchanged.
  - `crates/sims-vm/src/buy/commit.rs`: `Interpreter::sell_wall_object`;
    `crates/sims-vm/src/boot/buy_mode.rs`: `Lot::buy_sell_wall_object`,
    `Lot::buy_wall_drag` and `Lot::coop_wall_sale_pick`;
    `crates/sims-vm/src/buy/types.rs`: `WallObjectSale`.
  - `crates/sims-vm/src/coop/snapshot.rs`: the rollback checkpoint of
    `restore_coop_snapshot`.
- **Closes:**
  - row 5 of
    [`20261204-legacy-sims-sim-rescan-and-residuals-audit.md`](20261204-legacy-sims-sim-rescan-and-residuals-audit.md)
    (#784) in `sims-people`, behind a switch that `sims-game` turns on in
    Wave 16 (§1.6);
  - the `sims-vm` half of row 15 of the same audit, and of §6 of
    [`20261204-sims-game-wave15-cutaway-door-window-and-buy-ui-followups.md`](20261204-sims-game-wave15-cutaway-door-window-and-buy-ui-followups.md)
    (#790). The `sims-game` half is §2.6;
  - the co-op checkpoint residual of
    [`20261204-sims-sim-architecture-resize-and-body-scale-state.md`](20261204-sims-sim-architecture-resize-and-body-scale-state.md)
    (#792).
- **Unchanged:** `Saved::FORMAT` (18), `SNAPSHOT_FORMAT` (32),
  `PROTOCOL_VERSION` (12), `ALBUM_FORMAT` (2), `COOP_SNAPSHOT_VERSION` (3),
  `ratchet.txt` (28/28), and every crate outside `sims-people` and
  `sims-vm`.

## 1. Item 5: the skin holds its bones

### 1.1 What 1.91 does

1. **No reset per frame.** The skin's update `0x5992b3` never puts a bone
   back at rest. Each layer's channel (`0x597c4c`) writes a bone's
   translation (`+0x30`) and rotation (`+0x3c`) only when:
   - no layer above has claimed the bone this frame;
   - the layer's weight is above 0.

   A bone no layer writes keeps what the last layer to write it left. A
   blending bone at a partial weight blends from that held value, not
   from rest.
2. **Rest only for a new skin.** A skin is made at rest: `0x5a06d4` copies
   the skeleton at `0x598da3`. The person's initialization `0x58831d`
   makes the skin once for each person object, when the object is made or
   read by a load. Neither the animator's reset (`0x589220`), a layer added
   or taken away, nor new clothes (`0x5888d3`) makes it again.
3. **The head's turn is not held.** `0x590b27` saves the head bone (`+0x154`),
   turns it for the draw and puts it back. The next frame starts from the
   held, unturned bone.
4. **Only a drawn skin samples** (`+0x109`). The bones a skin holds
   therefore depend on every frame it was drawn.

### 1.2 What the port does

- `Player::pose_held(held, …)` samples the layers onto `held` in place, as
  `0x597c4c` does, then returns a copy with the head turned (1.3). A clip
  that cannot load leaves `held` alone. A `held` of another bone count
  starts again at rest.
- `Player::pose` (and `pose_with_layer_interpolation`) is `pose_held` over
  a fresh rest pose, so its output is unchanged.
- `People` keeps one `HeldBones` per person it has posed, apart from the
  person's loaded body, so new clothes keep the bones.
- The layers are sampled onto the held bones once for each animator state
  they reach (`HeldBones::sampled`, a `SampleKey` split out of the render
  cache's `PoseCacheKey`). A frame that changes only the ground, the body
  scale or the head's turn misses the render cache but reuses the held
  bones, turning the head on a copy. It does not sample the layers again
  over their own result.
- Only a drawn body samples. A hidden person (object data word 34) or a
  body placed out of the lot's bounds is still posed for what it carries,
  but over a copy of the held bones, which stay as they were.
- `People::posed` and the lot's draw sample. `People::posed_leaving_held_bones`
  poses the same way but samples nothing, posing over copies, for a
  caller that shows a person apart from the lot's draw.

### 1.3 When a skin starts again at rest

`HeldBones::follows` is false, and the bones start again at rest, for:

- a person not posed before;
- an object that now has another type under the same ID;
- another skeleton (by name or bone count);
- a skin the simulation made again. `World::translated_bones` notes which
  bones a layer has translated since the skin was made, and the
  simulation forgets them when it drops the skin: a person made, removed,
  sent away or travelling. A set that lost a bone since the last frame is
  therefore a new skin.

Each frame, before anyone is left out of the draw, every held skin is
checked. A person who is gone, has no animator, has another type, or has
lost a noted translated bone is forgotten. So a skin the simulation makes
again while its person is off the lot is seen, even when the set has grown
back past the old one by the next draw.

These also start a skin again, with its cached pose dropped:

- `People::object_removed(id)` (signal `0x87`);
- `People::models_rebuilt()` (a lot read again);
- turning the switch either way (every skin).

### 1.4 Why it is off by default

The ratchet was run with holding forced on. The first scene of each
sequence passed. Four later scenes failed:

| Scene | People | Floor |
|---|---|---|
| lot96 vendor (tick 1031) | the image's hash changed | — |
| pet kitchen | 95.53% | 99.68% |
| pet groceries | 95.34% | 97.46% |
| pet plate | 96.04% | 99.67% |

The recorded scenes are replayed in one game, posing people only at each
scene's tick, so a scene held the bones of the last scene drawn. 1.91 drew
every frame between them. Posed on every update instead, the Goths' lot
showed no bone that differed from the rest-pose path over 400 updates
(`held_bones_start_at_rest_and_again_for_a_new_skin`).

So the switch is off by default, which keeps every current caller and the
ratchet pins as they were. `sims-game` compiles untouched.

### 1.5 Item 5 residuals

- **The initial walk pose.** `0x58831d` poses a new skin with clip 3 and
  the walk `0x14` at the anchors `+0x174` / `+0x170` before its first
  frame. A new held skin starts at plain rest.
- **Loads.** A load makes every skin again, so held bones start at rest
  after one. `World`'s saved poses are not read as a seed.
- **Superset skins.** `translated_bones` notes only translations. A skin
  made again whose layers soon translate every bone the old one had (a
  superset) is not seen as new.
- **Undrawn people.** A person `People` leaves out of a frame (off the lot,
  hidden, not loaded) samples nothing, as in 1.91. A caller that draws
  only part of the lot holds what it last drew.
- **The skin's clock.** 1.91 updates a drawn skin on each frame whose clock
  moved, or when forced. The port samples once for each distinct animator
  state. So a partial-weight layer that stays at one phase over several
  drawn frames blends into the held bones once, where 1.91 may blend it
  again on each such frame. Which frames 1.91 forces was not measured.

### 1.6 The Wave 16 hook

- `sims-game` calls `people.set_hold_bones(true)` where its live loop poses
  people on every drawn frame.
- The pie menu's portrait (`crates/sims-game/src/people.rs`, its
  `self.people.posed(world, i32::MAX)` call) switches to
  `posed_leaving_held_bones`. Otherwise a portrait of someone the house
  view does not show (another level) would move their held bones.
- The ratchet harness must pose every update between recorded scenes
  before the ratchet is re-pinned with holding on. Until then it stays off
  there.

## 2. Item 15: Control-click sells a door or window from its wall

### 2.1 The press, verified

With Control held (`0x485a43`), the object tool in mode 3 or 4 sets `+0x79`
(`0x485a68..0x485a7c`). The press with `+0x79` and `+0x77` set
(`0x48654d..0x4866e2`):

1. takes the held cursor off the lot when it is on it
   (`0x48655f..0x486576`, `0x421963`);
2. gets the level from `0x49295d`;
3. turns the point into a lot position with `0x4a6885(&out, &point, 0)`
   (the view's virtual `+4`);
4. picks with `0x4a68a5(&point, level, 2 + (mode != 3))`. This is the
   view's virtual `+0x28`, `0x4aa713`: the sprite pick, the same one the
   pointer's move calls with 1. Wave 15 §6 called `0x4a68a5` a wall-cell
   finder, which is not accurate;
5. sells what the pick finds (2.2);
6. plays `0x492b05` for a refund of 0 and `0x492ad4` otherwise
   (`0x486675..0x486683`);
7. records the undo (`0x48ba19(id, 3, refund, tool)` → `0x493259`);
8. runs the object's `UserPickup(0)` (`0x4866d8`);
9. calls `0x487df3`, which refreshes the control panel (`0x4cf966`) when
   the tool's `+0x98` is set.

The sprite pick with argument 2 counts only objects whose data word 40 has
bit `0x8000` (a door), and with 3 only bit `0x4000` (a window), whether found
or as the first tile's fallback (`0x4aa894..0x4aa8f5`).

### 2.2 The port

- `PickFor::{Any, Pointer, Door, Window}` is the pick's argument 0 to 3.
  `PickFor::wall_drag(mode)` gives `Door` for mode 3, `Window` for mode
  4, and `None` otherwise. `Lot::sprite_pick_for(kind, &PickPoint, rect)`
  takes it.
- `Lot::buy_wall_drag(&cursor)` is the pick the drag asks for with that
  cursor in hand, or `None` when the drag does not run (no scaled mode 3
  or 4 class, or a stale cursor).
- `Lot::coop_wall_sale_pick(held, &at, rect)` is the co-op peer's pick
  (2.4). It reads `held`'s class as `buy_wall_drag` does, then picks on
  a copy of the world with `held`'s whole group taken off the lot. It
  changes nothing.
- `Interpreter::sell_wall_object(world, id, held, budget_category)`:
  1. `id` must be on the lot and carry the bit its pick takes;
  2. its master must be in the door list or the window list (`0x6e57a8`
     or `0x6e5790`, `0x48692b`; `Interpreter::build_list` 1 or 2, which
     Wave 15 numbered 0 and 1);
  3. it must pass `CanDelete` (`Interpreter::delete_check`, the object's
     virtual `+0x70`);
  4. the refund is its value (`0x43219a`) as the held class refunds it:
     nothing without `+0x78`, `ftol(value × 0.8 + 0.5)` with `+0x77`. It is
     paid into the held object's category (`0x4929fb`);
  5. the Undo record keeps the placement with its occupied slots and the
     *scaled* refund as its price;
  6. `USER_PICKUP` runs and the object leaves the lot, still registered
     for Undo.

  A failed check returns `Ok(None)` and changes nothing.
- `Lot::buy_sell_wall_object(&mut cursor, &at, rect)` is the entry point.
  It takes the pick's point (`PickPoint`) and rectangles rather than an
  object, because the press picks after it hides the held cursor:
  - it acts only with a scaled mode 3 or 4 class in hand
    (`Interpreter::pick_up_class`); otherwise, or for a stale cursor, it
    returns `Ok(None)`;
  - it hides the held cursor when it is on the lot, whether or not anything
    is sold;
  - it then picks on the hidden-cursor world, so the object in hand is
    never what it finds; a pick that finds nothing sells nothing;
  - a sale goes on the Buy Undo stack and clears both Redo stacks, as
    `Lot::buy_sell` does. Objects only the Redo stacks named are purged,
    except the held cursor's own: a door or window in hand that a Redo
    record still names stays;
  - it works on a copy, so any fault leaves the lot and `cursor` as they
    were;
  - it is refused while a co-op session is attached (2.4).
- The catalog's doors and windows are multi-tile groups. The port does not
  arm their group cursor (`0x463050`) yet, so today the entry is reached
  with a door or window picked up from a wall (`Lot::buy_pick_up`, whose
  class is list 1 or 2 in mode 3 or 4, scaled).

### 2.3 Data word 43

`delete_check` needs bits 2 (movable) and 8 (deletable) of data word 43. On
the Goths' lot, the doors' word 40 is `0xa480` and the windows' is
`0x6480`.

### 2.4 Co-op

A co-op peer holds no cursor in the shared world, so
`buy_sell_wall_object` is refused while a session is attached. The sale
travels as the existing `BuyBuildEdit::SellObject`, so `PROTOCOL_VERSION`
stays 12. The held door or window is local to the peer, as a co-op buy
preview is. Because a peer's pickup is only a preview, the door or window
it shows in hand is still placed in the shared world, where a plain pick
would find it, by its rectangles or as the first tile's fallback.
`Lot::coop_wall_sale_pick` takes its group off a copy before picking, as
the press hides the cursor.

`SellObject` picks the object up (`buy_pick_up`) and sells that cursor
(`buy_sell`), so the refund follows the sold door's or window's own class
(mode 3 or 4, scaled: the same ×0.8) and is paid into its own category,
not the held object's. Like every co-op sale it then purges the object at
once, with no Undo record. Both differences already hold for every co-op
sale, and are not new here.

### 2.5 Item 15 residuals

- **Signal `0x91`.** An object whose build type is 6 sets `[0x6e57d0]`
  (`0x48660c..0x48661f`), which sends signal `0x91` when the press ends
  (`0x4868ff`). It is not ported, as for the other tools.
- **The hover half** (`0x485a8b..0x485b08`), the hidden sprite and bit 4,
  belongs to `sims-game` (2.6).
- **The tool's `+0x20` total**, which the press lowers by the refund
  (`0x48666d`), and the panel refresh `0x487df3` are not modeled.
- **Catalog group arming** `0x463050`, as above.
- **Occupied slots under the placement bypass.** With `move_objects` on,
  1.91's `CanDelete` passes at once (`0x43544c`), occupied slots included.
  The port's shared `delete_check` still refuses an occupied part, as it
  does for every Buy Mode sale. No installed door or window holds an
  object in a slot.

### 2.6 The `sims-game` caller hook for Wave 16

- **Press.** In `crates/sims-game/src/game/pointer/press.rs`, the Buy-mode
  branch (and the Build-mode one) starts the object drag when
  `self.buy_selected`, `self.buy_cursor` or `self.coop_buy_preview` is
  set. Before that, when `self.ctrl_held` and
  `lot.buy_wall_drag(&cursor)` is `Ok(Some(kind))`:
  1. build the `PickPoint` and rectangles as `crates/sims-game/src/pick.rs`
     `sprite` does for its
     `lot.sprite_pick(depth, ground, level, camera.rotation, point, …)`
     call;
  2. call `lot.buy_sell_wall_object(&mut cursor, &at, rect)`;
  3. on `Ok(Some(sale))`, play `UI_archtool_delete` (`0x492b05`) for a
     refund of 0 and `UI_moneyback` (`0x492ad4`) otherwise, as
     `crates/sims-game/src/game/tool_sounds.rs` maps them;
  4. do not start the drag or commit on release.

  Under co-op, with the preview's `existing_object_id` as `held`, call
  `lot.coop_wall_sale_pick(held, &at, rect)` and send
  `BuyBuildEdit::SellObject { object_id }` for what it finds. It is also
  the gate: `None` for a preview that is no door or window.
- **Hover** (`0x485a91..0x485aa8`). With the same gate, hide the held
  object (`Lot::buy_hide`), pick with
  `lot.sprite_pick_for(kind, &at, rect)` (under co-op,
  `coop_wall_sale_pick`) and mark the result with bit 4 in
  `Game::pointed`. The notes on `Game::pointed`, `ctrl_held` and the
  test in `crates/sims-game/src/game/tests/edits_and_catalog.rs` that say
  the drag is not ported change with it.

## 3. The co-op restore checkpoint

`Lot::restore_coop_snapshot` puts its checkpoint back when the restore
fails, for example on a fingerprint mismatch. `restore_inner` clears
`auto_save_requested` (the auto-save the simulator still owes its drain,
`0x46daa5`) and `declined_trip`, and the checkpoint did not hold them, so a
failed restore lost both. The checkpoint now keeps them and puts them back.

## 4. Tests

- `sims-people` unit (`person.rs`):
  - a bone no layer writes keeps its held pose;
  - translation and rotation are held apart;
  - a partial weight blends from the held pose;
  - the head turn is drawn but not held;
  - a clip that cannot load leaves the held pose alone;
  - a held pose of another skeleton starts again at rest.
- `sims-people` unit (`lot/held.rs`): a new skin starts at rest; the skin
  is kept while its translated bones only grow; another type or skeleton
  is a new skin; held bones start again only for a new skin; gone people,
  retyped objects and remade skins are forgotten.
- `sims-people` unit (`lot/tests/held.rs`, with an install): a sampled
  state reuses the held bones; a hidden person samples nothing; every new
  skin starts at rest (the object removed, the models rebuilt, the switch
  turned, and a skin made again while its person is off the lot); a
  query leaving held bones samples nothing.
- `sims-people` integration (`tests/integration/lot/held_bones.rs`, with an
  install): off by default; the first frame equals the rest-pose path; 400
  updates posed every frame match it; a skin the simulation made again,
  and the switch turned off and on, match it too. The Goths' poses never
  part from the rest-pose path, so the unit tests above seed a held pose
  to show that each new skin starts again.
- `sims-vm` unit (`pick.rs`): the drag's pick by mode, and the flag each
  pick takes.
- `sims-vm` integration (`build_terrain_pool_roof/wall_sale.rs`):
  - a synthetic window sold for 80% into the held category, with its Undo
    and Redo;
  - each tool sells only what its pick finds;
  - refusals change nothing: another mode, a class without `+0x77`, no
    flag, an object gone or off the lot, outside the lists, failing
    `CanDelete`, an occupied slot (with the placement bypass on or off);
  - the refund follows the value and the class;
  - with an install, on the Goths' lot: window 72 sold with window 74 in
    hand, which stays held, and `buy_wall_drag` names the window pick; a
    click that sells nothing only hides the cursor, and a stale cursor
    changes nothing; the press never finds the window in hand; a sale
    keeps the window in hand that a Redo record names; a fault during the
    sale leaves the lot and the cursor as they were, and so does one
    after the refund is paid (in `USER_PICKUP`), the funds, the
    architecture spend and both history stacks included; the co-op pick
    never finds the previewed window, still placed.
- `sims-vm` integration (`coop.rs`):
  `coop_refuses_the_local_wall_object_sale` leaves the cursor and the
  fingerprint unchanged.
- `sims-vm` unit (`coop/tests/snapshots.rs`): a restore that fails its
  fingerprint keeps the owed auto-save and the declined trip.
