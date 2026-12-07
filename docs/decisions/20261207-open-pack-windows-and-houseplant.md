# open-pack: windows on the starter house, and a fern that needs watering

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/house.rs` (`[[window]]`, `WINDOW_WALL_STYLE`);
  - `crates/sims-antics/src/art.rs` and `manifest.rs` (`FurnitureShape::Window` and `Houseplant`);
  - `open-pack/` (`open-window`, `open-houseplant`, `starter-house.toml`);
  - `crates/sims-game/src/open_pack.rs` (window walls, save slot v6).

## What was decided

- `open-window` is a window in the engine's sense. It has object type 8, sets the `flags2` bits
  `LightSource` and `Window`, has light (data word 51) 40, and needs a wall behind it.
  - The room count adds its light to the room's window light. The daylight scales that, and it
    counts in the room's score.
  - It is never one of the room's lamps.
- It is a group of one lead tile (master 0x7F00_00C0, pane 0x7F00_00C1), because the VM builds a
  type-8 object only through a multi-tile group's factory.
- `[[window]]` in `starter-house.toml` hangs a window against a wall segment on one side of a
  tile (`west`, `north`, `east` or `south`).
  - The window faces away from the wall.
  - The segment keeps its wall but takes wall style 22, a window's style.
  - Style 22 still bounds rooms, so the rooms stay indoors.
  - It is one of the styles the wall tool sells a portal with, so Build Mode sells the window
    with its wall, as it does a door.
  - The open pack's wall art draws style 22 as a plain wall.
- The starter house has five windows:
  - two in the Living Room;
  - one each in the Kitchen, Bedroom and Bathroom.
- `open-houseplant` (Open Potted Fern, §75) dries out a point every 300 ticks.
  - Healthy (moisture 50 and over) has room impact +3.
  - Thirsty (20–49) has room impact 0.
  - Wilted (under 20) has room impact −2.
  - Each state has its own graphic, and the room is recounted when the state changes.
- The fern's `Water` interaction is offered only when the fern is thirsty or wilted. It is
  locked while in use, routed, and safe to cancel (a cancelled watering keeps what it has
  poured).
  - It pours up to five times, which fills even a bone-dry fern if a point dries away while it
    pours. Only a watering that fills the fern counts as done.
  - It advertises Room +80, so a Sim in the room waters a wilted fern on its own.
- One fern stands in the Living Room's north-west corner.
- The save slot goes from v5 to v6, so a save of the windowless house does not load into the
  new one.
- The `.antics` files reuse the shapes `wall_phone` and `trash_can`, because the v2 parser does
  not know the new shape names. `window` and `houseplant` are v1 manifest shapes.

## Known limits

- **A window bought in Buy Mode keeps its wall plain.**
  - The style a window gives its wall is a definition word that `.antics` does not set yet.
  - So the wall tool does not sell a bought window with its wall.
  - Demolishing that wall leaves the window standing.
- **The wall tool reads only the tile on the camera's side of a segment.** It finds a window
  only from the two views that face the window's side of the wall.
- **A sold starter window's wall keeps style 22.** Only walls styled by a window definition go
  back to style 1. The open pack draws style 22 plainly, so this does not show.

## What would reopen it

- `.antics` setting a definition's wall style. Bought windows would then style their walls, and
  the wall tool would sell them.
- A window shape in the v2 parser.
- Harness evidence that the original lights a room from a window differently from what the
  tests show.
