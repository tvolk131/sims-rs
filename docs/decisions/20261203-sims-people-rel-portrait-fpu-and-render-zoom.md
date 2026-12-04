# sims-people: skinning runs at single precision; relationship faces built at run time; the smooth-zoom and high-DPI design

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-people/src/skin.rs`: the module documents the x87
    control word skinning runs under. New test
    `the_originals_blend_formula_is_plain_f32_at_single_precision`.
  - `crates/sims-people/src/lot/portrait.rs` (new):
    `People::render_relationship_strip`, `relationship_sitter` and
    `REL_ICON_FACE`, with install-free tests.
  - `crates/sims-people/tests/integration/lot/rel_portrait.rs` (new): the
    install test `relationship_strips_render_for_people_on_and_off_the_lot`.
- **Closes:**
  - `sims-content` item 11 of `docs/legacy-mining-audit.md` (the skinning
    FPU control word): verified, and noted in `sims-people`.
  - `sims-render` item 2 of the audit (the smooth-zoom and high-DPI design
    reference): the design is written down here (section 3).
- **Advances:** `sims-vm` item 3 of the audit (a relationship icon for a
  type with no portrait strip). The rendering is in `sims-people`. The `sims-game` and
  `sims-ui` hook is described in section 2 and not made here.
- **Supersedes:** the guess in
  `20261203-sims-people-materials-wiggle-and-skinning` (§3) that "the
  precision during skinning is probably not single". It is single.

Everything here was read from the 1.91 image (`sims-image-00400000.bin`,
base `0x400000`), from the disassembly only, and from
`legacy-final:crates/sims-render` and `legacy-final:crates/sims-content`. No new live
captures. The ratchet is unchanged: nothing the game draws today changes.

## 1. The x87 control word during skinning

### What the legacy prototype did

`legacy-final:crates/sims-content/src/character_geometry.rs:252-262`:
`update_loaded_vertices` called `update_loaded_vertices_with_control`
with `0x037f` (64-bit significands, round to nearest, all exceptions
masked), and that function accepted only `0x037f` or `0x003f` (24-bit
significands).

### What 1.91 does

**The blend never loads a control word.** The main text section has
these `fldcw` sites:

- the game's: `0x4eedf5`, `0x4ef072` and `0x4fad92`;
- the C runtime's, from `0x63613e` on.

`0x483d3b` disassembles as `fnstcw`, but it is data after the `ret` at
`0x483d28`.
None of the sites is in `0x599bf2`, `0x59a020` or `0x59a4e9`.

**The transform sets its own.** `0x5a8260` (mode 6 for positions, mode 2
for normals) calls a kernel from its table at `0x6d2048`, chosen by the
mode and by the processor's feature words (`0x6f7734`, `0x6f7738`,
`0x6f773c`), and for some modes a second one from `0x6d20c8`. The x87
kernels live in a separate code section. They call `0x665000` (eight call
sites, `0x665218..0x66543a`), which saves the word at `0x6f77d0` and loads
`(old & 0xfcff) | 0x3f` at `0x665020`: single precision, every exception
masked, the rounding bits kept. The x87 kernels of modes 2 and 6, the
two skinning uses, load the saved word back at `0x6655ac`. The vector kernels compute in single precision by
construction.

**The game installs single precision and keeps it installed.**

- `0x4eedc7..0x4eedf5` runs inline in the constructor `0x4eeb9a`. The
  constructor is called by the factory `0x4eeb32` (0x144 bytes), which
  `0x4eea5f` stores at `0x6feb64` and `0x5d5f71` calls.
- `0x4fad5c` runs from `0x4f1ae9` (21 call sites in the interface, from
  `0x4f8d91` to `0x56b779`) and from `0x4f7550`.

Both do the same thing:

1. `fnstcw` the current word.
2. Keep it if the precision bits are 0 (`test ch, 3`), the six exception
   masks are all set (`cl & 0x3f == 0x3f`) and the rounding bits are 0
   (`test ch, 0xc`).
3. Otherwise load `((old & 0xfcff) | 0x3f) & 0xf3ff`, and return 1.

The inline copy saves the old word at `+0xfe` of the object and the
"changed" flag at `+0x100`. The object's teardown (`0x4ef05f..0x4ef072`)
reads the same two fields, at `+0xf6` and `+0xf8` from a base 8 bytes
further in. It loads the old word back when the flag is set.

From the Windows default `0x027f` the result is `0x007f`. Bit 6 is
reserved and reads as 1. So that word is single precision, round to
nearest, every exception masked.

**The C runtime puts the word back.**

- `_ftol` (`0x63612f`) loads a truncating word and restores the caller's.
- The math routines (`cos` at `0x637154`, and its kind at `0x636dfc`,
  `0x636eac`, `0x638020`, `0x63924c` and `0x63ce00`) load `0x027f` from
  `0x689558` unless the caller's word already is that, then restore it.
- `_control87` (`0x6424d7`) is called only from inside the runtime
  (`0x636adc..0x647472`), around its own work.

**So skinning runs at single precision.** The transform rounds each x87
operation to a 24-bit significand under its own word, and every operation
of the blend (`0x59a59f..0x59a617`) does so under the game's word, at
round to nearest. (The rounding inside the transform is the caller's,
which the game keeps at nearest.) The legacy default of `0x037f` is not what 1.91 runs. Its
other value, `0x003f`, has the same precision, rounding and masks as
1.91's `0x007f`.

### What changes in the port

No arithmetic changes. `sims-people` computes skinning in plain `f32`.
Under single precision the x87 gives the same bits for each operation, as
long as no result leaves `f32`'s exponent range, and no mesh coordinate
comes near that.

The new test `the_originals_blend_formula_is_plain_f32_at_single_precision`
pins two things:

- `0x4fad5c`'s word arithmetic, over the Windows default, the legacy
  values and others;
- that 1.91's own interior blend formula, operation by operation as
  `sims_core::Ext` models the x87 under that word (`oracle_coordinate`),
  gives the same bits as the formula in plain `f32`, on 567 sampled
  inputs from `3e-5` to `124` in size. It models the word rather than
  observing the live FPU, and it checks the formula, not the port's
  `skin`, which blends another way.

This settles the open question of
`20261203-sims-people-materials-wiggle-and-skinning`. Its try of 1.91's
blend at single precision ran at the precision 1.91 uses. It failed four
ratchet scenes, two of them with fewer people pixels matching, so
precision does not explain the gap. The remaining
candidates are:

- the order of operations in `0x5a8260`'s kernels (mode 6 for positions,
  mode 2 for normals), and which kernel the processor selects, compared
  with the port's `Transform::point` and `Transform::vector`;
- the steps after skinning (projection, rasterization).

The port keeps its lerp until a capture of skinned vertices tells them
apart. That residual stays open, with a narrower search.

## 2. Relationship faces for a type with no `BMP_` 2003

### What 1.91 does

**`0x4e94a4(index, image)` asks for the strip.** It is called by the
dialog's named relationship icon (`0x4367ae`) and the relationship
panel's card (`0x5283c0`). `index` is the type's place in the interface's table of
person types (`0x6f2698`, 0x44 bytes an entry, looked up by `0x4e8c0d`).
In order, it tries:

1. **Slot 2 of the entry** (image at `+0x1c`, dirty byte at `+0x20`). If
   the dirty byte is set, it first rebuilds the faces without writing
   them: `0x4e8c5d(index, 8, 0)` at `0x4e94d0`.
2. **The character file.** If the slot is empty, `0x4e9260(entry, 0x7d3)`
   reads `BMP_` 2003 from the type's file, and `0x4e899e(2)` keeps it in
   slot 2.
3. **A new build.** Otherwise `0x4e8c5d(index, 8, 1)` at `0x4e952c`
   builds the faces and writes them into the file: `0x4e8dc8` →
   `0x4e9000`, with the resource name at `0x6c9e0c`, then the definition's
   virtual `+0x1c` at `0x4e8feb`.

It returns whether the image ended up non-empty.

**Which person is drawn.** `0x4e8c5d(index, flags, write)` resolves the
person first:

- `0x4e893e` gives the entry's definition; with none, there is no build.
- `0x4e9608` finds the first person of the type on the lot, in the person
  registry's order (`[registry + 0x84]`, `World::people`). With flags
  other than 0x10, that person is used as dressed now.
- Otherwise, if the definition passes its virtual `+0x20` test
  (`0x4e8cc6`; `sims-vm` reads it as "the type's file is writable",
  `0x4067b3` → `0x4174dc`), `0x4e9652` makes a person of the type through
  the object factory (`0x4e9692`), and `0x4e8fc0` → `0x44123f` removes it
  after the build. Making it can fail (a definition that is not a person
  type or is grouped, or a failed placement), and then there is no build.
- Either way the person is dressed before each frame (`0x4e7801` calls
  `0x58a178`). What the temporary person wears is what its creation and
  that dressing give; the disassembly alone does not show it is always the
  type's default outfit.

**How the strip is drawn.** Flag 8 is `0x4e7448`:

- a 200×40 image (`0xc8 × 0x28`);
- five 40×40 frames from `0x4e77c6`, at pitch `π · [0x66941c]` (−5°) and
  yaw `π · [0x669420]` (+18°);
- the crop `[0x4c, 0x2d, 0x7a, 0x7d]`, and a `5, 5, 5, 5` record at
  `[ebp−0x38]`;
- the backgrounds `0xd10000`, `0x882e2f`, `0x405d5f`, `0x20934c` and
  `0x00ca39`, red through green.

Each colour is packed as 5-5-5 when the display's pixel format word
(`[0x6e48bc] + 0x34`) is 1, and as 5-6-5 otherwise (`0x4e750d`).

The dialog's icon shows the third frame: the source rectangle is moved by
two fifths of the width (`0x4367dd..0x4367fb`). The card picks the frame
from the relationship's score instead: `min((score + 100) / (width / 5),
4)` (`0x5283fa..0x528424`), as `sims-ui`'s card already does
(`crates/sims-ui/src/hud/relationships.rs:289`).

### What the port had

- `caf_preview::render_portrait(body, PortraitKind::Relationship2003)`
  already draws `0x4e7448`'s strip (`REL_2003_*`), for the 5-6-5 display.
- `sims-ui` resolves the relationship icon from `Faces::moods` or the
  file's `BMP_` 2003 (`crates/sims-ui/src/dialog/icons.rs:515-532`), and
  shows nothing for a type with neither.
- `sims-vm` already makes 1.91's temporary person for the slot-1 portrait
  (`crates/sims-vm/src/primitives/ui_effect.rs`, around line 760): the
  writability gate, the creation through `0x4e9692` and the dressing.

### Decision: the helper (this change)

`People::render_relationship_strip(world, guid)` draws a type's strip as
`0x4e7448` draws it, from one of two bodies:

- **On the lot:** the first person of the type in `World::people`
  (`relationship_sitter`, `0x4e9608`), with the body `People` has loaded
  for them, so as they are dressed now. The caller runs `People::update`
  first, as for `People::posed`.
- **Off the lot:** the type's default outfit: a blank record through
  `Cast::residents_in`, which dresses it from the type's body strings as
  the simulation has them (`Cast::rows_of`: the definition's, under any
  rows the simulation wrote). This stands in for `0x4e9652`'s temporary
  person without making one. It does not run the eligibility test, the
  creation or the dressing, so it is a default body, not one 1.91's
  scripts chose.
- **Errors:** the result is an error when the person on the lot has no
  loaded body, or when the type is not a person type.

`REL_ICON_FACE` (2) names the frame the dialog's icon shows.

Tests:

- `the_sitter_is_the_first_of_the_type_in_registry_order` pins
  `0x4e9608`'s order: registry over object ID, and people only.
- `the_relationship_icon_shows_the_middle_face` pins the frame and its
  background.
- The install test boots the install fixture lot and, for each type on
  the lot:
  - checks that the on-lot strip is `render_portrait` of that person's
    loaded body;
  - removes the type's people and builds the strip off the lot;
  - checks that both are 200×40 with a head in each frame;
  - compares each with the strip 1.91 saved in the type's character file
    (`BMP_` 2003). A missing chunk skips the comparison; a file that
    cannot be read fails the test.

  On the fixture's three types, both strips match the saved one but for
  at most one pixel of 8000, and no pixel is off by more than 8 on any
  channel. The test asserts those counts (at most 1, and 0). Since the
  fixture's people wear their types' defaults, the test also gives the
  first type's sitter the second type's record and outfit, keeping its
  type, and updates and draws from that one world: the first type's
  strip then differs from its default in over 100 pixels. So the
  on-lot strip follows the loaded body, not the type. A type that is not
  a person gives an error.

### The caller hook (not in this change)

The hook belongs in `sims-game`, which holds both `People` and
`sims_ui::household::Faces`:

Keep `0x4e94a4`'s order, with slot 2's dirty state tracked apart from
whether `Faces` holds an image:

1. **Dirty first.** `0x4eb0eb` releases all seven slots of an entry and
   marks each dirty when a person's outfit or model changes, so the hook
   drops the strip `Faces` holds then. `World::dirty_portraits` follows
   only slot 1's byte (`+0x18`), so the hook needs a slot-2 set next to
   it, or the same event. When the relationship icon or card asks for
   `guid` and slot 2 is dirty, rebuild first, without writing the file
   (`0x4e8c5d(index, 8, 0)`): this can replace a strip the file already
   holds, so it must come before step 3. The dirty mark is cleared only
   when a non-empty image is kept (`0x4e899e` clears the byte at
   `0x4e89ce` only then). If the rebuild and the file both give nothing,
   the slot stays dirty and the next ask tries again.
2. **The slot.** If `Faces::moods(guid)` holds an image, use it.
3. **The file.** Otherwise read the type's `BMP_` 2003 and keep it in
   `Faces` (what `sims-ui` does today).
4. **The build.** Otherwise build it (`0x4e8c5d(index, 8, 1)`), keep it,
   and try to write it to the file (see the file write below).

A build resolves its body as `0x4e8c5d` does, and dresses it before
each frame on both paths (`0x4e7801` → `0x58a178`), including a sitter
already on the lot. A parity build runs that dressing in `sims-vm`
(its `outfits::dress_person`, as the slot-1 portrait setup does), then draws the body it gives. Off the lot, it also uses
`sims-vm`'s temporary-person setup for the eligibility test and the
creation. A build that 1.91 would skip (not eligible, or creation fails)
leaves the slot empty. Until that is wired,
`people.render_relationship_strip(world, guid)` after `People::update`
is the stand-in: the sitter's loaded body as `People` has it, not dressed
again, or the type's default outfit off the lot.

The `Canvas` becomes an image as `caf_screen.rs`'s `canvas_to_image`
does (the strip is already quantized to 5-6-5), kept with
`Faces::insert_moods(guid, image)`. `sims-ui` cuts the frame itself
(`icons.rs:531-532` for the dialog's third frame,
`hud/relationships.rs:289` for the card's score frame), so it needs no
change beyond the order above.

What stays open on the simulation side, for `sims-vm` and `sims-sim`:

- **The temporary person's random draws.** An off-lot build makes and
  removes a person (`0x4e9652`, `0x44123f`). That draws from the C
  runtime's stream, as the slot-1 builds `World::portraits` counts do.
  A relationship icon shown in a dialog for a type with no strip and no
  one on the lot therefore moves the stream in 1.91. The port's Dialog primitive
  does not count slot-2 builds.
- **The file write.** Step 4 writes `BMP_` 2003 into the character file
  (`0x4e9000`), as `World::generated_portrait_2002` records for `BMP_`
  2002. It checks the definition's virtual `+0x20` (the file is writable)
  at `0x4e9031` first, for an on-lot sitter's build too, and writes
  nothing when that fails. A strip built once would then be read from the file on the
  next load. The port writes nothing.
- **5-5-5 displays.** The port draws the 5-6-5 strip only, as for every
  portrait.

## 3. Smooth zoom and high-DPI: the design reference

`docs/vision.md:81-82` asks for "smooth zoom, high-DPI". The port has the
original's three zooms (`sims_render::Zoom`) and integer pixel doubling
(`crates/sims-game/src/app/window.rs:108-120`, `window_scale`). The
legacy renderer had a continuous-zoom design. This section keeps every
part of it worth keeping, and decides how the port would build it.

### What `legacy-final:crates/sims-render` did

- **Camera** (`lib.rs:404-475`):
  - `Camera { level, width, height, rotation, zoom: f32, center }`.
  - Both formulas take a point after `rotated(p − center)`: the camera
    centre subtracted (its `y` is the floor's elevation, `floor`), then
    the quarter-turn rotation (`(x, y, z)`, `(−z, y, x)`, `(−x, y, −z)`,
    `(z, y, −x)` for rotations 0 to 3).
  - The float projection `((x − z) · 64, (x + z) · 32 − y · 78.38367) ·
    zoom`, with the origin at `(0.5 · width, 0.57 · height)`.
  - The float depth `0.5 − ((x + z) · 0.61237246 + y · 0.5) · 0.02`.
  - At zoom 1.0 a tile is 128 pixels wide: the near zoom. 0.5 is the
    medium zoom and 0.25 the far one.
- **`sprite_zoom`** (`lib.rs:416-428`). It picks the authored zoom:
  - 1 (far) below 0.375;
  - 2 (medium) below 0.75;
  - 3 (near) otherwise.

  The pixel scale is `zoom / ((1 << level) / 8)`. The thresholds are the
  midpoints between the native scales, so a sprite is drawn between 0.75
  and 1.5 times its authored size. Only below the far zoom does it shrink
  further, and above the near zoom it grows without bound.
- **Sprites** (`lib.rs:898-950`):
  - A sprite's quad starts at `screen(center) + offset · pixel_scale`, and
    its corners are `origin + corner · pixel_scale`. So the DGRP screen
    offsets scale with the pixels, while world offsets (tile units) go
    through the projection.
  - Its depth is the projected depth of `back = center − 0.45 · front`.
  - Each texel adds `(1 − byte / 255) · depth_scale`, where
    `depth_scale = (depth(back + front) − depth(back)) / 0.4`
    (`world.wgsl:22-28`).
- **Floors and walls** take the material image of the authored zoom
  (`floors.rs:292`, `walls.rs:292`). A wall's slope class is
  `Δy / zoom`, and its tilt is `(4 << level) / texture height`
  (`walls.rs:310-325`).
- **Composition** (`gpu.rs`, `world.wgsl`):
  - Colour is `Rgba8UnormSrgb`, sprite depth `R8Unorm`, and the target's
    depth `Depth32Float`, compared `LessEqual` (the original's `<=` ties).
  - Texels are sampled nearest (`gpu.rs:163-166`), and alpha 0 is
    discarded.
  - `depth_range.rs` refits every depth into `[0.05, 0.95]` with one
    positive affine map when any falls outside `[0, 1)`, which keeps ties
    and order.
  - A frame with a censor box is composed on the CPU and uploaded whole
    (`gpu.rs:188-199`), because the mosaic draws on the random stream.
- **Limits and picking.** A scene needs a level of 1 or 2, a width and
  height from 1 to 4096 pixels, and a finite positive zoom
  (`lib.rs:578-588`). The grass texture is at most 4096 wide
  (`grass.rs:52`). Picking is in scene pixels; "the client handles
  viewport letterboxing and DPI" (`lib.rs:490`).
- **The legacy client** (`legacy-final:crates/sims-app/src/support.rs:62-110`):
  - It fits the scene into the widget's logical bounds by aspect,
    `fit = min(bounds.w / scene.w, bounds.h / scene.h)`, and centres it.
  - It multiplies that rectangle by the DPI factor for the GPU viewport.
  - Picking subtracts the letterbox offset from the logical pointer and
    divides by `fit`, then drops points outside the scene.

### What does not carry over

- The float projection and depth are superseded by the original's
  integer projection (`0x4b3c88`) and depth tables
  (`20261114-render-uses-originals-depth-values`).
- The GPU pipeline, the depth refit and the per-sprite scaling are
  superseded by the exact CPU canvas
  (`20261114-drawing-lot-starts-own-crate-cpu`).

Scaling each sprite would break what that canvas keeps exact:

- the integer per-pixel `<=` depth test;
- the censor block sizes, which depend on the zoom (2, 4 or 8 pixels);
- the wall cuts and the grass, which are drawn per authored zoom;
- the 5-6-5 packing.

### Decision: compose at the authored zoom, scale when presenting

1. **The simulation and the exact canvas keep the three zooms.**
   Everything 1.91 decides by zoom uses the authored zoom:
   - the zoom-out limit on house 99 (`Zoom::zoom_out_on`);
   - the censor block size;
   - the speech portraits (`BMP_` 2005 at the medium zoom, 2006 at the
     near one);
   - the pie head and the people's pixels per unit.

   The ratchet and the captures compare that canvas.
2. **Smooth zoom is a client scale `s`** in near-zoom units, as the legacy
   camera had it: 0.25, 0.5 and 1.0 are the far, medium and near zooms at
   one pixel to a pixel.
   - The authored zoom is chosen by the legacy thresholds (0.375, 0.75).
   - The frame is composed at that zoom, over the area the window shows
     divided by the present factor `f = s / native`, so `f` is in
     `[0.75, 1.5)` between the extremes.
   - The canvas is then presented scaled by `f`.
   - A zoom change animates `s` over time on the client only.
   - The authored zoom changes when `s` crosses a threshold. The game's
     zoom commands set `s` to a native scale, so the original's three
     steps stay exact.
   - The camera keeps a world point fixed on screen while `s` changes:
     the view centre for the zoom commands, the point under the pointer
     for a wheel. That holds both within one authored zoom and across a
     switch, since the camera centre is in tile units and only the
     authored zoom's own pixel snap rounds it.
3. **Two surfaces.** Today one canvas holds both the lot and the
   interface. With smooth zoom they split:
   - **The interface canvas** (HUD, dialogs, panels: the original's 2D
     art) is in logical pixels, the window's logical size. It owns the
     800×600 minimum (`canvas_size`) and scales by `dpi` only, never by
     `s`.
   - **The lot canvas** is in authored-zoom pixels. It covers the
     interface's lot view divided by `f`, rounded up so the view fills,
     and is presented under the interface scaled by `f · dpi`. It is not
     held to 800×600: at an 800×600 logical window and `s = 0.74` (the
     medium zoom, `f = 1.48`) it is 541×406.
   - Anything the simulation reads from the lot view's size gets the lot
     canvas's size. No such reader is known; one must be listed before
     building this.
4. **High-DPI.** The present factors are `dpi` for the interface and
   `f · dpi` for the lot.
   - When a factor is an integer, keep today's nearest-neighbour
     doubling, which is crisp and exact.
   - Otherwise scale with a smoothing filter. That is a presentation
     choice with no parity claim.
   - The 4096-pixel cap per canvas stays, but it bounds a tile, not the
     view. The lot canvas jumps at a threshold: a 4000-pixel view needs
     about 2667 lot pixels just below `s = 0.75` (medium, `f ≈ 1.5`) and
     5334 at it (near, `f = 0.75`), so clamping `s` cannot keep the switch.
     A lot view larger than 4096 lot pixels on a side is composed as tiles
     of at most 4096, each the same camera over its part of the view (the
     renderer takes a viewport origin for that), and presented side by
     side.
5. **Pointer and picking** take two inverse transforms. A physical point
   maps to an interface pixel by `dpi` (as `canvas_point` does today),
   and the interface's hit test runs first, as it does now. A point the
   interface passes to the lot maps on by subtracting the lot view's
   origin and dividing by `f`. The point stays fractional through both
   steps and is rounded down to a lot pixel only for the lot's `pick::at`
   (and to its tile, when the view is tiled).
6. **Nothing is shared or saved.** Zoom is local to each player
   (`docs/vision.md:127`), so `PROTOCOL_VERSION` (12) and `Saved::FORMAT`
   (18) do not change.

This is the whole of what `legacy-final:crates/sims-render` held for item 2.
The crate's other knowledge stands as follows:

- ported (the censor mosaic, the sprite blit, the floors, roads, pools,
  walls and cutaway);
- deliberately dropped (the device shims and the portrait jobs, whose
  knowledge is in `caf_preview.rs`);
- or left to the `sims-ui` preview-fitting edges and the person-portrait
  fallback of items 3 and 4.

Once those land, nothing in the crate is left to mine. Deleting it is not
part of this change.

## Verification

- `cargo test --release -p sims-people` passes with `SIMS_INSTALL` unset
  and with the reference install. The latter runs the new
  install test.
- `RUSTDOCFLAGS="-D warnings" cargo doc --release -p sims-people --no-deps`
  passes, both public and with `--document-private-items`.
- The ratchet is untouched (`ratchet.txt` unchanged), and so are
  `Saved::FORMAT` (18) and `PROTOCOL_VERSION` (12).

## Residuals

- **Skinning arithmetic.** The precision is settled. The blend formula's
  gap to the ratchet is open, with `0x5a8260`'s kernels the next
  suspect.
- **The relationship-icon hook.** It is to be made in `sims-game` as
  section 2 describes, along with the slot-2 dirty event, the off-lot
  build through `sims-vm`'s temporary person (and its random draws), the
  `BMP_` 2003 file write and 5-5-5 displays.
- **Smooth zoom and high-DPI.** This is a design only; nothing is built.
