# The pointer palette, the second of moving, material tints and the grass rows above 327

*Decided 2026-11-29.*

This follows up the residuals #520 and #522 left. Every item was read in
`Sims.exe` Complete Collection 1.91 before it was written. The new code is
in `sims-render` and `sims-people`, and the public API only grows:
`Highlights`, `TransientMoving`, `draw_with`,
`draw_lot_with_preview_and_highlights`, `multi_tile_group`,
`Canvas::draw_pointed`, `canvas::tint_pointed` and `sims_people::tint`.
`Highlights` is `#[non_exhaustive]`, so it is built from `Default`.

Nothing the ratchet draws changes. All 12 scenes keep their hashes and
floors, because what triggers these effects is not in the recordings.

## The pointer palette (`+0x620`)

**Trigger.** When the pointer reaches an object, `0x48c8cf` calls
`0x4320da` with new `+0x114` bits. Which bit depends on the interaction
list (`+0x30`..`+0x34`, entries of `0x44` bytes, `0x48c898..0x48c8b5`):

- If the list has entries, the object is the first entry's (`+8`) and the
  bit is bit 0, the pointer palette.
- If it is empty, the object under the pointer gets bit 3 instead. That
  draws it at `level × 0.8` (context `+0x36`), not in the pointer palette.
  This is not ported.

- If the object's master is a multi-tile group (`+0x118` → `+0x14`),
  `0x4320da` walks the lead's part list (`+0x190`, then `+0x18c`). It sets
  the bits on every part and calls `0x434101` on each.
- A dynamic group (its callback function 8 is `0x42344e`) is the
  exception: only the tile under the pointer is marked.
- Otherwise it does the same for the object alone.

**Draw context.** The sprite draw `0x4378bc` sets the context flags
(`0x437a99`):

- context `+0x35` = `+0x114` bit 0;
- context `+0x36` is cleared unless `+0x114` bit 3 is set;
- context `+0x38` is set by `+0x114` bit 4.

**Palette choice.** The blitter (`0x4c7740..0x4c779c`, `0x4c8262..0x4c82c4`)
takes the first match:

1. `+0x820`, on an earlier flag;
2. `+0xa20`, the red blocked tint, on `+0x38`;
3. `+0x620`, the pointer palette, on `+0x35`;
4. otherwise the lit table `0x4b954a(level)`, or `level × 0.8` on `+0x36`.

**How `+0x620` is built.** `0x4b9299` builds it with
`0x4b9395(1, 1.0, [0x6f0168] = 0.09)`, which calls `0x49bbfe(rgb, 1.0, 0.09)`.
That function splits the colour into Y, U and V:

- R and G are stored as `f32`. B stays on the x87 stack.
- Y and U are stored as `f32`. V stays on the stack.
- The new luma is `Y' = Y + 0.09`. Each channel is rebuilt, stored as
  `f32`, clamped to 0..1, and taken as `trunc(c × 255 + 0.5)`.

That adds 23 to a grey on each channel. The room's light is not applied.
`tint_pointed` ports this to the bit, using the file's constants.
`SpriteShading::Pointed` puts it after the blocked tint, in the blitter's
order. `Highlights::point(world, id, dynamic)` marks the whole group, or
the tile alone when the caller says the group is dynamic. The render crate
does not read callbacks, so the caller decides.

**The ride on lot 96.** In `lot96-fair-1016` we drew the ride unbrightened.
Putting our ride's pixels through `tint_pointed` reproduces 7,923 of the
box's 9,067 mismatching pixels exactly in 5-6-5. So the original drew the
ride with this palette: it had the pointer, or its menu was open.

The recording does not hold the pointer, so the ride's `leave_out` stays.
`draw_with` with the ride's group pointed is the call to use once a
recording notes the pointer. `draw_lot_with_preview_and_highlights` takes
a Buy Mode preview as well; a blocked preview that is also pointed stays
red.

## The second of moving (`0x434101`, `0x434657`, `0x4aaedd`)

**Start.** A change to an object calls `0x434101`. It climbs to the
outermost holder (`0x4325b5`) and calls `0x434657(1, 0)` on it. That sets,
on the holder and everything it holds (`0x434750` onwards):

- `+0x15c` = 1;
- `+0x158` = the clock `0x6e54e0`, in milliseconds;
- `+0x154` = `0x7fffffff`.

**Floors.** Each object checks its own floor first (`0x434702..0x43470d`).
If its level (`+0x110`) is above the one shown (`0x4a6757`), its state
does not change. If it is moving after that check, `+0x158` and `+0x154`
are reset all the same (`0x43472c..0x434744`). So an upstairs object does
not start moving while the camera shows downstairs. One already moving
does not end, and its clock starts again.

**Draw.** Each draw of a moving object sets `+0x154` to the clock
(`0x4378ef`), unless `[0x6d61b4]` is 0. That value starts at 1.

**End.** The presenter ends the state with `0x434657(0, 0)` (`0x4aaec9..0x4aaef1`).
It does so only once two things hold:

- more than the time-out has passed since `+0x158` (a signed `jle`, so
  exactly 1000 ms keeps it);
- the object has been drawn since the change.

**Time-out.** The time-out comes from vtable `+0x18` (`0x43458c` for an
object). It is the longest of 1000 ms and the time-outs of what the object
holds. `+0x188` makes it `0x7fffffff`, and so does a person (`0x4226b6`).

**What keeps an object moving outright.** Two things do, and neither
expires:

- a definition flag (`+0xca` bit 0), at `0x4346c9` and `0x4aaea9`;
- an option, `[0x6e48bc] + 0x5c`.

The definition flag is the `animated` flag that `moving_roots` already
reads.

**Port.** `TransientMoving` ports the timer: `changed`, then `drawn`, then
`expire`. `Highlights::moving` feeds the ids into the draw key's moving
bit.

- `changed` marks the outermost holder's whole tree, as `0x434657` does.
- `changed` and `expire` take the viewed level (`Camera::level`) and apply
  the floor check to each object in the tree.
- `expire` looks only at roots, as the presenter does. A root that is past
  its time-out and drawn since clears its whole tree.
- A tree that holds a person never expires, as a person's time-out is
  `0x7fffffff`.
- `removed` drops an id that is deleted, and `expire` drops any id no
  longer in the lot, so a reused id does not inherit the state.
- `+0x188` is not modeled.

**Why `near-r3-down-0816` stays as it is.** Its column at x 486 and 487 is
the stool and counter swapping order, as #520 found. The ref's column is
near-constant (`293841`), while ours shows the texture under it.

The scene was paused for 16,817 ticks before the shot. Nothing in the lot
changes while it is paused, so the trigger must be something the recording
does not keep: a pointer move (`0x4320da` calls `0x434101`), or a stool
not drawn since its last change. Neither the real-time clock nor the drawn
state is in the recording, so the floor stays.

## Material tints (`0x5a1a8f`)

**The flags.** A person's draw (`0x590c20..0x590c61`, called at `0x590f14`
when the flags change) passes three flags:

- `a`: bit 0 of person word 84 (`+0x634`) or word 68 (`+0x614`);
- `b`: bit 0 of word 74 (`+0x620`);
- `c`: bit 1 of word 74.

The bob over a person (`0x5862b2..0x58634d`) passes these instead:

- `a`: word 68 bit 0 alone;
- `b`: word 74 bit 0, or the holder hidden (data word 34), but never for
  the standard bob (`+0xfc` = 1);
- `c`: word 74 bit 1.

**No flag.** Each mesh goes back to the graphic's mode (`[0x6d6390]` = 2)
and the white material: diffuse and ambient 1, specular and emissive 0.

**A flag set.** `a` wins over `c`, and `c` over `b`. Diffuse, ambient,
specular and emissive all take one colour, with alpha 128/255:

| flag | colour (of 255) |
| --- | --- |
| `a` | 17, 255, 241 |
| `c` | 17, 255, 128 |
| `b` | 248, 248, 255 |

**The blend.** A mode-2 mesh with `a` or `b` sets `+0xc4` bit 1. The test
reads the raw flags, not the colour chosen, so `b` with `c` blends in
`c`'s colour. The draw
then blends with `SRCCOLOR` / `INVSRCCOLOR` (`0x5d3659..0x5d3682`): each
channel becomes `s·s + d·(1−s)`, and the alpha is unused. Mode 1 and mode 2
modulate the texture by the lit vertex colour (`0x5d35db..0x5d3608`).

**Port.** `sims_people::tint` ports the flags, the colours, the blend
choice, the Direct3D vertex light (emissive plus the material times the
light, held to 0..1) and the blend. `Tint` keeps the three raw flags;
`colour_of` picks the colour and `blends` reads `a` and `b`.

The person and bob draws do not call it yet. No scene the ratchet compares
has a person with these words set, so nothing could check the wiring.

## The grass rows above y = 327

**Where.** `far-r0-cut-0816`, `lot96-fair-1016` and `home-1002-after-portal`
all mismatch in the grass in rows 304 to 326. The count grows towards row
326 and stops dead at 327.

**What.** The 5-6-5 deltas are a whole grey step either way: (±1, ±1, ±1)
and (0, ±1, ±1). That is the grass dither's parity, which a column takes
from its clipped `(y + height) & 1` (`0x49da59`).

**Possible cause.** The original draws the static picture once for each
rectangle in its dirty list. `0x4ad1cd..0x4ad218` sets the clip
(`0x6f0c10`, `0x6f0c14`) from the list at `+0x88`, so a boundary in that
list would cut columns.

**Probe (not kept).** Cutting every grass column at 327, as two rectangles
would, made all 12 scenes worse. `far-r0` surface fell from 99.85% to
99.31%, with new mismatches on both sides of the line. So it is not a plain
split at 327.

**Still open.** Which rectangles the original's list held for these shots.
The list is run-time state that the recordings do not keep.

## Measured

The ratchet is unchanged: 12 of 12 pass, at the same hashes and floors,
run twice. With `SIMS_RATCHET` unset, the test skips cleanly.
