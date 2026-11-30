# The money box over a person, and the live panel's write of the sign

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/{tick.rs, interpreter.rs, boot.rs}` and
    `crates/sims-vm/src/primitives/ui_effect.rs`
  - `crates/sims-ui/src/overhead.rs` (new)
  - `crates/sims-render/src/scene.rs`: `object_screen`
  - `crates/sims-game/src/hud.rs` and
    `crates/sims-game/src/game/{drawing.rs, ticking.rs, tests.rs}`
  - `crates/sims-game/tests/{ratchet.txt, integration/goth.rs}`
- **Track:** Game parity wave, residuals of the Scenario 3 ratchet record
  (the box over the person) and of the portrait tips record (person data
  70).

Public API changes:

- `sims_vm::UiEffectEvent::Overhead { person, value }`, a new variant;
- `sims_vm::boot::Lot::save_sign`;
- `sims_ui::overhead` (`Overhead` with `of`, `size`, `rect` and `surface`,
  `LIFETIME`, `FONT`, `POINT_RIGHT` and the colors);
- `sims_render::object_screen`;
- `sims_game::hud::Hud::{show_overhead, clear_overheads, draw_overheads,
  sign_to_save}`.

No snapshot, store, save, envelope or protocol format changes. The boxes
are interface state and are not saved, as in the original.

## Result

| scene | frame | surface | objects | people | panel |
| --- | --- | --- | --- | --- | --- |
| `lot96-vendor-1046` | 99.41% → 99.43% | 99.83% → 99.88% | 99.61% | 25.95% | 99.43% |
| `downtown-post-outfit-sim` | 99.80% | 99.99% | 99.90% | 94.20% | 99.59% |
| `pet-groceries` | 99.60% | 99.94% | 99.74% | 78.43% | 99.23% |

The other 25 scenes keep their hashes. No floor is lowered:
`lot96-vendor-1046`'s frame and surface floors go up. The help topics
dialog test stays at 0 differing pixels.

- **The money box.** At `lot96-vendor-1046` (far zoom) and
  `pet-groceries` (near zoom) the original shows the money the Sim just
  spent (`$5`, `$10`) in a box over their head. Ours now draws it. Both
  boxes match the original pixel for pixel in RGB565, a one-pixel border
  around them included. This was checked by hand on the ratchet's
  difference images: the ratchet itself pins only the shares and our
  frame's hash. At `pet-groceries` the box falls inside the pause
  notice's left-out rectangle, so only the vendor scene's shares move.
- **The sign.** `downtown-post-outfit-sim` loses its left-out rectangle
  over the sign in the portrait balloon's title (53 by 14 pixels), with
  the same shares as before at display precision. The Sim's sign was 0
  in the replay, and the original's live panel had written it. Ours now
  writes it too, and the title matches.

## Decision 1: a person's tick hands word 1 to the interface

The person's tick already cleared a nonzero person word 1 (`0x45ce61`).
The original hands the value to the interface first (`0x4a69aa`), and so
does the port now. The tick pushes `UiEffectEvent::Overhead` into the
update's UI effect sink, as UI Effect's highlights go. The world is not
touched, so the streams and the world's hash do not move.

The kinds are those `0x4a69aa` tells apart:

| value | shown | colors |
| --- | --- | --- |
| below -20000 | -20000 less the value, as a number (`"%d"`) | magenta on black (`0x4d356a`) |
| -20000 up to -10000 | -10000 less the value, with a sound | gold on black (`0x4d3516`) |
| -10000 and up | the value as money, as the funds box writes it | green on navy (`0x4d34f7`) |

The tick still refuses the sound kind, as before: its sound is not
ported.

Money is written by the locale's currency formatter, the same call as the
funds box makes, so `$1,348` and `-$5`. The text color is the job panel's
lit performance color (`[0x6f2ab0]`). The fill is the text fields' fill
(`[0x6f2aa4]`).

## Decision 2: one box a person, for 100 ticks of the simulator's clock

The interface keeps a surface for each person in a map (`0x6f76f8`,
`0x4d322c`). The entry holds:

- `[+0]` the surface;
- `[+4..+0x10]` its rectangle;
- `[+0x14]` the clock when it was made;
- `[+0x18]` whether it was drawn.

A value is drawn into the surface only if the entry is new, or the clock
is more than 100 past the entry's. Otherwise the box keeps its text and
its age (`0x4d334d`).

The clock is the simulator's tick count (`[simulator + 0x98]`), which
counts up only when the lot ticks (`0x46d39c`). It is the port's
`World::ticks`. So the box stays while the lot is paused, as in the
capture, where it stood through a paused screenshot and the two after.

The person's draw (`0x437e68`, objects whose type is a person) looks up
the entry. If the clock is less than 100 past the entry's, the person's
draw puts the surface on the screen. Otherwise it removes the entry
(`0x437f65`). The test is unsigned, so a clock gone back, as after a
restore, also drops the box.

The port keeps the boxes in the game's HUD (`Hud::show_overhead`). It
draws them after the people and the objects that hold someone
(`Hud::draw_overheads`), and adds them to the frame's dirty rectangles.

The map is keyed by the person's object, and the port's IDs can be
reused, so a box also keeps its person's GUID. A box whose ID now holds
another object is dropped. A restore (`Hud::forget`) and a co-op
snapshot (`Hud::clear_overheads`) drop every box. Each is a world the
boxes were not made in.

## Decision 3: the box's size and place

- **Size.** The text is measured in font 7 (`[0x6f2ae0]`). The surface is
  that rectangle, 4 wider and 4 higher. It is filled with the background,
  and the text is drawn at (2, 2) (`0x4d3288..0x4d32af`).
- **Place.** The surface is centered across on the person's screen point.
  Its middle row is `0xaf >> (3 - zoom)` above the point, at zoom 3
  (near) 175 pixels, at 2 87, and at 1 (far) 43 and 4 more
  (`0x437ea8..0x437f04`). The blit (`0x49b994`) puts it there as it is,
  clipped to the view. The port also makes each box as a surface of its
  own, and copies it clipped to the house viewport, so a box never
  reaches the panel strip.

The person's screen point is where an unheld object at the person's
position stands (`sims_render::object_screen`, `0x4b97ea`), one pixel
right (`POINT_RIGHT`). That pixel is measured, not traced. At far and at
near zoom, both at rotation 0, the original's box is one pixel right of a
box centered on that point, and the same pixel for pixel once moved.

## Decision 4: the live panel writes the selected person's sign

The live panel's selection hook (`0x51c5a6`) runs on a live update with
flag 8. The flag is set by a change of the selection (`0x4cf9c4`, at
`0x4cfa57`), by going to live mode (`0x4ce432`), and by a press on a
portrait, which runs the hook at once (`0x51bd8f`). The live panel gets
the update only in live mode (`0x50a98d`).

The hook works through these steps:

1. It finds the selected person among the family (`0x51c5ef..0x51c607`).
2. It takes their first person on the lot, or else the neighbor's record
   (`0x4ea662`).
3. It skips a pet (person data 65 above 1, `0x51cd17`).
4. Where data 70 is 0, it writes the sign whose traits are nearest
   (`0x4841fc`, `0x51cd44`).

The port runs it once a frame before the panel draws (`Hud::sign_to_save`,
then `Lot::save_sign`). It runs on the first live frame and on the first
live frame after the selected person changes. A press on a portrait runs
it at once, before any tick, as `0x51bd8f` does.

The write is made between updates, as the interface makes it, and is no
order. It does change the world, so a world drawn in live mode differs
from one never drawn: its hash and its save hold the sign, as the
original's would. Only one behavior in all the game's files reads data
70: an expansion object's script, which copies its user's word. The
strict pins step the lot without the interface, and check the tick and
the random streams, so they do not see the write. In co-op the write is
skipped, since it would change one peer's world and not the others'.

## Tests

- `sims_ui::overhead`:
  - the kinds;
  - the money text and colors;
  - the box's size, its place at each zoom, and its pixels.
- `sims_game::hud`: the hook runs on going live and on a new selection,
  and not otherwise.
- `sims_vm::boot`: `save_sign` writes only over 0, and only for a person.
- `sims_game::game` (open pack):
  - the box shows over the selected Sim;
  - a second amount within 100 ticks leaves the first in the box;
  - a sound kind shows nothing;
  - over a hidden Sim the box is kept but not drawn, and the rectangle
    returned is the one drawn;
  - the box is gone 100 ticks on;
  - at exactly 100 ticks a new amount is still refused and the box is
    then dropped, and one tick later a new amount shows.

  The open pack's Sims are saved with person word 1 set (500 and 600), so
  their first tick shows those boxes.
- `sims_game::game` (open pack): the open pack's Sims are saved with no
  sign. The first live frame writes the selected Sim's sign, and a press
  on the other Sim's portrait writes theirs at once, each the nearest by
  traits.
- `integration/goth.rs`: the live panel's hook on the Goths. Each Goth's
  sign is already saved, so nothing is overwritten and no one else's word
  changes.
- The ratchet: the three scenes above.

## Residuals

- **The point's pixel.** `POINT_RIGHT` is measured at rotation 0 only.
  Which of the original's placements sets the person's `[ebx + 0x10]` is
  not found.
- **Draw order.** The original draws a box with its person, so an object
  drawn after the person in the lot's order covers it. The port draws
  every box over the lot and the people. No scene shows a box behind an
  object.
- **Where a box is not drawn.** A box whose person is hidden (object data
  34), off the lot, or on a level above the view's is kept but not drawn,
  as the people's draw skips them. It is not known whether the original's
  person draw runs there.
- **IDs reused within an update.** A box keeps its person's GUID, so an
  ID taken by another object after the box was made drops it. A person
  removed and replaced at the same ID within one update, or by the same
  character, keeps the box.
- **The clock's tick.** The box's age is read from the world after the
  update that made it. The original reads its clock inside the person's
  tick. Whether these differ by one tick is not checked: the capture's
  screenshots around the end of a box are 20 or more ticks apart.
- **The sound kind** (-20000 up to -10000) still fails the tick.
- **The hook's sampling.** The port tells a run of the hook by the mode
  and the selected person each frame, and at a portrait press. So a press
  on the portrait of the person already selected, and a trip out of live
  mode and back between two frames, do not run it again. That matters
  only if a script clears data 70 in between.
- **Signs the port does not write:**
  - for a member of the family who is not on the lot (`0x4ea693`, into
    the neighbor's record);
  - when the Relationships panel's card tip opens (`0x528c9c`), which the
    port does not have;
  - in co-op.
- **The lot's changed flag.** The sign write does not mark the lot as
  changed, so a lot that has not ticked can be left without the save
  prompt while its world holds the new sign. Whether the original marks
  it is not traced. A save made after the first live frame holds the
  sign, as the original's would.
- **The interface's object** (`[[0x6f2a58] + 0x84]`), whose absence stops
  `0x4a69aa` from showing anything, is taken to be there on every lot.
