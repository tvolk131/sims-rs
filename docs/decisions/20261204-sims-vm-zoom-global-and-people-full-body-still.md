# The zoom global's writer, and the full-body still's last stage

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/boot/state.rs`, with `boot/tests.rs` and the new
    `boot/tests/zoom.rs`
  - the new `crates/sims-people/src/full_body.rs`, and its line in
    `crates/sims-people/src/lib.rs`
  - this ADR
- **Closes:**
  - the `sims-vm` boundary of the Wave 12 ADR
    ([§4](20261204-sims-game-wave12-zoom-global-space-dialog-thumb-resample.md)):
    `Lot::set_zoom_global`;
  - the `sims-people` resample follow-up of #769
    ([ADR](20261204-legacy-sims-content-resampler-portrait-and-rescan-audit.md),
    the reachability table's `0x593775` row), which this entry corrects.

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` 12 and `ALBUM_FORMAT` 2.
Nothing calls either addition yet, so `sims-game` is unchanged. The
ratchet's 28 scenes pass, and `crates/sims-game/tests/ratchet.txt` is
unchanged.

All addresses are Complete Collection 1.91, read from its disassembly.

## 1. `Lot::set_zoom_global`

**1.91.** The simulator's signal listener `0x46d2c2(signal, value)` picks
its case by subtracting from the signal. Case 0xf9 at `0x46d2e9` is two
instructions: `mov ax, [ebp+0xc]` and `mov [ecx+0x14], ax`. The globals
start at `+0x10`, so this writes global 2, with no check on the value or
on the simulator's state. (Case 0xe4 next to it writes `[ecx+0x16]`,
global 3.) The zoom setter `0x4a7b92` sends 0xf9 when the zoom changes
(`0x4a7db0`), and the house load forces it once (`0x4a8610`).

**The port.** `Lot::set_zoom_global(zoom: i16)` follows
`Lot::set_free_will` and `Lot::set_edit_budget`:

- It writes global 2 in the lot's world.
- It writes the same global in the world kept for a shown dialog
  (`asking`) and for a special panel (`asking_special_panel`), so a tree
  that resumes from either sees the zoom.
- It stores any value, whether the load has finished or the lot has
  halted, as `0x46d2e9` does.
- It needs no `Saved::FORMAT` bump: the globals are already saved, and a
  test restores the zoom through a save.

**Still open (`sims-game`).** The caller: 1 for far, 2 for medium and 3
for near, on every zoom change and once per house load. The co-op choice
in the Wave 12 ADR §4 stays with that change.

## 2. `0x593775` is the web export's full-body still

**What the #769 row said.** This entry replaces that row (the
reachability table of
[the #769 ADR](20261204-legacy-sims-content-resampler-portrait-and-rescan-audit.md)). It named `0x593775` as the live
Create-a-Family turntable's resample, at `[0x672054] / w` across and
`100.0 / h` down. Both parts are wrong.

**What `0x593775` is.** It is the `0x4ba79c` call at the end of
`0x592e07`, which draws a Sim's full-body still. Every path to it starts
in the family web export:

- `0x4e2e4c` calls one of the export's two page writers, `0x4dcaf0`
  (`0x4e2fee`) or `0x4dde45` (`0x4e2f9f`), picked by the family's house
  field `+0x110`.
- Both call `0x4dc8ce` (`0x4dd11d`, `0x4de420`), which calls `0x4eae51`
  (`0x4dcab9`).
- `0x4eae51` picks a pose clip from the person's flags (`[esi+0x60e]`:
  one clip for a dog, one for a cat, one for anyone else). It calls
  `0x4e80af` (`0x4eaf38`, `0x4eaf71`, `0x4eafa2`) with a phase of 1 for
  the two pet clips and 0 otherwise, times 0.01.
- `0x4e80af` is the only caller of `0x592e07` (`0x4e80f5`), and hands
  the picture to the widget (`0x5a5f79`). The background is `0xffffff`,
  made a pixel word at `0x4eae9e`.

The live preview (`cWin3DView`, `0x56cd9a`..`0x56d039`) draws straight
into its `100×220` viewport, as `caf_preview::render_turntable` already
does. It has no resample to port.

**The axes.** The pushes before `0x593775` are 0, the rectangle, the
surface, `220 / h` (`[0x672054]`), then `100 / w` (`[0x66674c]`). The
first argument is therefore `100 / w`, across, and the second `220 / h`,
down. The #769 row had them the other way round.

**Where it draws.** `0x592e07` renders into the `(0, 0, 200, 440)`
rectangle (`0x592e20`) of the 3D device's surface (`[[0x6e48bc]+0x3c]`,
`0x592ea3`). The `200×440` surface it allocates (`0x592e34`..`0x592e83`)
only keeps what that rectangle and its depth buffer held before. Every
step below stays inside the rectangle, so the port works on its pixels
alone.

**What `0x592e07` does after its render** (`0x5934f3`..`0x593775`):

1. **Recentre.** `0x4c357c` finds the box of the pixels that are not the
   background word.
   - `0x4c362e` counts the background rows at the top and bottom.
   - `0x4c3738` finds the fewest leading and trailing background pixels
     over the rows between.
   - It fails only for an all-background surface.

   The box is copied into a new `(0, 0, width, height)` surface
   (`0x59359b`, `0x5e28a6`) and the rectangle cleared to the background
   (`0x5935ed`). The box is copied back with its left edge at `(200 - width) / 2` (`cdq`,
   `sar`: cut toward zero) and its bottom edge 40 pixels (`0x28`) above
   the surface's.
2. **Fit.** The rectangle is grown to the `100:220` aspect
   (`0x593678`..`0x593747`):
   - `[0x67205c]` is 0.45454547 and `[0x672058]` is 2.2.
   - The target is the other side times one of them, plus a half, cut
     toward zero (`0x636128`).
   - The target is capped at 440 or 200, and the odd pixel goes to the
     bottom or right edge.

   The rectangle is always the whole `200×440`. At the x87's 53-bit
   precision its width over its height is just under 0.45454547, and the
   narrow branch's target width works out to exactly 200. At 24-bit
   precision, which Direct3D may leave set, the ratio rounds to
   0.45454547 and neither branch runs. No edge moves either way.
3. **Resize.** `0x4ba79c` runs at a half on both axes, from `200×440` to
   `100×220`. Each side is the ceiling of the source's times its scale
   (`0x4ba89e`, `0x636b98`).

**Assumed, not shown.**

- The device surface is 5-6-5. `0x4ba79c` packs 5-6-5 when the device's
  format `[[0x6e48bc]+0x34]` is 2 and 5-5-5 when it is 1 (`0x4bb479`,
  `0x4bb448`). `0x4c357c`'s background compare depends on the format
  too. `hermite_resample` assumed 5-6-5 before this change.
- The surface has no colour key. `0x4ba79c` keys on the source surface's
  own flag (bit 2 of `+0x28`, key at `+0x24`, `0x4ba84c`..`0x4ba85f`),
  set through `vtable+0x68` (`0x5dfd3a`). Its fifth argument, 0 here,
  only says not to build an alpha surface (`0x4ba99a`).

**The port.** `sims_people::full_body` ports these three steps as pure
functions over the rendered surface:

- `recentre_full_body`;
- the private `fit_full_body_rect`;
- `finish_full_body`, which runs the existing `hermite_resample` with
  5-6-5 filtering.

Tests pin:

- the centring, including an odd spare width;
- that the box moves whole;
- that the background is compared as a 5-6-5 word;
- that the fit is a no-op on the whole rectangle, and both of its
  branches, the odd pixel, and both caps;
- that the still is the recentred surface halved.

**Not checked.** A box taller than 400 rows would start above the
rectangle's top edge. The port drops those rows. 1.91 blits into the
device surface, where they fall outside the rectangle; how its blit
(`vtable+0x9c`) clips them was not read.

**Still open.**

- The render half of `0x592e07`: camera, pose, lights and the `200×440`
  draw (`0x592e07`..`0x5934ee`).
- The web export's pictures. `sims-game`'s `html_export` draws none, so
  nothing calls `finish_full_body` yet.

What would reopen this: a 1.91 capture of an exported still that differs
from `finish_full_body` over the same surface.
