# open-pack: the starter house's rooms are indoors, joined by archways

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/house.rs` (`[[doorway]].object`, `DOORWAY_WALL_STYLE`);
  - `open-pack/` (`open-archway`, `starter-house.toml`);
  - `crates/sims-game/src/open_pack.rs` (the arch in a doorway's wall, save slot v5).

## What was wrong

The four rooms of the starter house (Living Room, Kitchen, Bedroom, Bathroom) were all room 0,
outdoors. Each `[[doorway]]` removed its wall segment. The room partition splits only on wall
bits, so a doorway with no wall joined the rooms on either side into one room. The flood from
the lot's corner (the outdoors) then came in through the porch doorway, so the whole house was
outdoors. Outdoors, only negative room impacts count, so a stereo or a lamp added nothing to
the Room motive.

## What was decided

- A doorway with an `object` keeps its wall segment, set to wall style 3. That is a door's
  style: the engine routes across it, and it still bounds the rooms.
- The object stands across the wall: its lead tile on the west or north side, its second tile
  on the other side.
- `open-archway` is that object. It is a two-tile door (type 8), unsold, and its door function
  (callback 15) walks the Sim up to its tile, holds it on the threshold for two ticks, and
  snaps it across (slot flag 0x800). It walks plainly, not through `approach_near`, because
  that helper clears `no_idle_interrupt` and would break a starving Sim's hold on its walk to
  food.
- The open pack's wall art cuts an arch into style 3. The wall is still drawn around it.
- The front door moves out to the porch wall.
- The save slot goes from v4 to v5, so saves from before this change do not load into the new
  house.
- A doorway without an object still removes its wall. A custom house can still have open-plan
  rooms.

## Consequences

- Living Room, Kitchen, Bedroom and Bathroom are separate indoor rooms. The porch stays outdoors.
- Every room impact now counts: the stereo's +4, the broken TV's −5, a clogged toilet's −12.
- A room can list a tile more than once, and the original counts what stands on it each time.
  So the tests compute the expected impact from the room's tile list instead of assuming
  each object counts once.
- With the rooms scoring well, the Room motive no longer drives Unclog or Repair on its own.
  So the toilet's Unclog and Repair also advertise Bladder.

## What would reopen it

- A real door object for the open pack, with a swinging leaf and an open/close state. It would
  replace `open-archway` in the doorways.
- Harness evidence that the original treats style 3 differently from what the tests show.
