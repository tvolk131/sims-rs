# sims-people: built-in materials carry their ambient and draw white on people; bone wiggle is inert; the skinning order is pinned

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-people/src/appearance.rs`: new `Material`
    (`Material::WHITE`, `Material::diffuse_rgba`) and `builtin_material`;
    `builtin_material_rgba` now derives from it, with the same values.
    `Body::load_lenient` draws a built-in material white.
  - `crates/sims-people/src/rig.rs`: the module documents the bone
    wiggle. New test `a_bones_wiggle_moves_nothing`.
  - `crates/sims-people/src/skin.rs`: the module documents 1.91's
    skinning order and arithmetic. New install-free tests of the order,
    the end weights and the interior blend.
  - `crates/sims-people/tests/integration/lot/outfits_and_offsets.rs`:
    the missing-override fallback expects white.
- **Closes:**
  - the ambient left Deferred by Decision 6 of
    `20261202-render-and-content-191-parity-residuals`;
  - item 18 ("bone wiggle noise") of `docs/legacy-mining-audit.md`;
  - the skinning-order test asked for under sims-render item 5 and (c)
    of `docs/legacy-mining-audit.md`.
- **Supersedes:** the colour part of the `0x5d1486` fallback in
  `20261130-people-render-world-person-outfits`. The fallback still
  names the built-in material at `0x6d63bc`, but it is drawn white.

Everything here was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`), from the disassembly only,
and against a read-only scan of the install's skeletons and meshes. This
ADR claims no new live-capture coverage. The ratchet is unchanged (see
Verification).

## 1. Built-in materials (`0x5d41db`)

### The table

`0x5d41db` clears a 0x50-byte record, sets its size word to 0x50 and
fills a Direct3D material (`Material` keeps its colour and power fields): diffuse at `+0x04`, ambient at `+0x14`,
specular at `+0x24`, emissive at `+0x34` and the power at `+0x44`. The
power is 5 (`0x40a00000`, `0x5d4575`). Specular and emissive stay 0. Both
alphas are 1 (`0x5d456a` for the ambient). The names are compared
case-sensitively, at `0x6d64a0`, `0x6d6498`, `0x6d6490`, `0x6d6488`,
`0x6d6480`, `0x6d6478`, `0x6d6470`, `0x6c0a4c`, `0x6d6468`, `0x6d645c`,
`0x6d6454`, `0x6d644c`, `0x6d6444`, `0x6d63bc` and `0x6d643c`. The
constants are immediates or the floats at `0x666578` (0.5), `0x666a40`
(0.6), `0x666a44` (0.4), `0x67363c`, `0x673638` and `0x673634`.

Twelve names set the ambient equal to the diffuse. Three do not:

| String | Diffuse (bits) | Ambient (bits) |
|---|---|---|
| `0x6d6454` | `3ea6a6a7 3ef8f8f9 3f33b3b4` | `3e808081 3e868687 3eb2b2b3` |
| `0x6d644c` | `3de8e8e9` ×3 | `0` ×3 |
| `0x6d6444` | `3f72f2f3 3f65e5e6 3f65e5e6` | `3f47c7c8 3f65e5e6 3f65e5e6` |

`builtin_material` returns the whole record for every name, and the new
test `the_builtin_materials_are_the_originals_table` pins every colour
to the bit, along with the alphas, the power, the zero specular and
emissive colours and the 8-bit colours of `builtin_material_rgba`, which
are unchanged.

### What a person is drawn with

On its normal path, the person-model build `0x58a178` ends
(`0x58d75e..0x58d776`) by calling
`0x5a1a8f` with the stored tint flags (`+0xf4..+0xf6`). Untinted,
`0x5a1abb..0x5a1bdb` walks every mesh's materials and sets diffuse and
ambient to 1 and specular and emissive to 0 (get `0x5d48df`, set
`0x5d484a`, which copies 0x14 dwords and keeps the texture at `+0x8c`).
Every caller of `0x58a178` builds a person this way: the portrait
(`0x4e7801`), the 3D views (`0x56d46b`, `0x56d75e`, `0x56d7ff`,
`0x56d83f`), the person draw (`0x590cb8`) and `0x588930`, `0x593180`,
`0x59345c`.

So, except after the two early exits under Residuals, a built-in
material's colours, diffuse or ambient, never reach a person's pixels:
by the time it draws, the material is white. A textured material is
white anyway: after `0x5cfefc` finds the bitmap, `0x5d44dc` asks
`0x5d41db` for the material at `0x6c0a4c` (white), and `0x5d44ed`
attaches the bitmap to it (`0x5d47f9`).

### Decision

- `Material` and `builtin_material` carry the table, ambient included,
  as data. `builtin_material_rgba` keeps its signature and its values.
- `Body::load_lenient` draws a built-in material with a white texel
  (`Material::WHITE`). This covers a mesh that names a built-in material
  and the `0x5d1486` fallback when a selected bitmap is missing.
  Before, it drew the fallback in its diffuse colour.
- The renderer's lighting is unchanged. It already treats the material
  as white (`raster.rs`'s `Lighting`, and
  `20261121-people-d3d6-pixel-centers-and-565-modulation`). Applying the
  ambient there would be wrong for the same reason.

The install's meshes name exactly one built-in material, the one at
`0x6d6468`, which is white in both readings. The bob meshes name a
capitalized grey that is not built in; `bob.rs` already draws them
white. So the change shows only on the missing-bitmap fallback, which
no ratchet scene has.

## 2. Bone wiggle (`0x595d9c`, `0x595de8`)

A bone keeps an integer gradient scale at `+0x78` and a float amplitude
at `+0x7c`. 1.91 reads them (`0x5958f7`/`0x5958fc` binary, `0x595ac1`/
`0x595ad0` text), writes them (`0x595bc8`/`0x595bda`) and copies them
(`0x598e83`/`0x598ea1`).

Each bone owns a noise object at `+0xe8`. Its constructor `0x59894b`
calls `0x598a6e(1)`, which builds four records. Each record takes two
words of `(rand() << 16) ^ rand()` (`0x598ac9`) and a two-value gradient
from `0x595d9c`, each value `((rand() << 16) ^ rand()) >> 8`, normalized
by `0x595de8`. If `gx² + gy² > 0`, `0x595de8` scales each value by the
float `scale / sqrt(gx² + gy²)` and rounds it with `floor(v + 0.5)`.
That is 32 draws of the C runtime's `rand` (`0x636c74`) per bone.
`0x595d65(scale)`, called after a bone is read (`0x595bf4`) and on a
copy (`0x598e90`), remakes the four gradients (16 more draws) when the
scale differs from the current one.

Nothing else reads the amplitude or a record: no pose, skin or draw
evaluates the noise. The only effect is the draws on the random stream,
which `sims-vm` already models (`Draws::skeleton` in
`crates/sims-vm/src/objects.rs`: 32 draws per bone, 48 when the scale is
not 1).

The install scan (5 skeletons, 173 bones) finds a wiggle on the arms,
hands and head of the adult and child skeletons only: scales from 400000
to 700000, amplitudes 0.02 or 0.05.

**Decision:** nothing to port in `sims-people`. The `rig.rs` module
documents the behaviour, and `a_bones_wiggle_moves_nothing` pins that a
wiggle on every bone leaves the pose unchanged.

## 3. Skinning order (`0x599bf2`)

`0x599bf2` calls `0x59a020`, which handles each binding row (stride
0x18) in two passes:

1. It transforms the row's vertices (first at `+4`, count at `+8`) into
   `out + first · 32`.
2. It transforms the row's blend vertices (first at `+0xc`, count at
   `+0x10`) into `out + (vertex_count + first) · 32`.

Both go through `0x5a8260`: mode 6 for positions, mode 2 for normals,
with no normalize bit. Then `0x59a196` calls `0x59a4e9`, which blends in
the mesh's list order through `0x59a55a`:

- `w ≤ 0`: skip.
- `w ≥ 0x8000`: copy the position and normal.
- Otherwise: each coordinate becomes `((32768 − w) · a + w · b) ·
  (1/32768)`, using the floats at `0x6720ec` and `0x6720e8`. The normal is
  then normalized by `0x49b698`, whose length is
  `sqrt((x² + y²) + z²)` (`0x49b6be`), times `1/len`.

The port (`skin.rs`) transforms every vertex first. Then, for each blend
in list order, it transforms the blend vertex and blends it into its
target. A blend reads only its own transform and its target, never
another blend vertex, so this is 1.91's order for every mesh the port
loads. With two blends on one target, 1.91 would blend the second into
the first's normalized result while the port normalizes once at the
end, but both mesh readers refuse such a mesh. The tests `blends_mix_the_transformed_vertices` and
`the_end_weights_keep_or_replace` pin it on a two-bone mesh whose bones
do not commute; the second also tells a copy at full weight from a lerp.

### The interior arithmetic: a residual

The port blends an interior weight as `a + (b − a) · w/32768` in floats,
and normalizes every normal at the end, not only the blended ones. The
first is a few units in the last place of the larger input away from
1.91's formula. The test
`an_interior_blend_stays_near_the_originals_arithmetic` holds the port
within `4 · ε · max(|a|, |b|)` of a single-precision oracle of 1.91's
formula, and shows they are not always equal. That bound is on the
inputs' scale: a result much smaller than its inputs can be thousands
of its own units in the last place away.

1.91's formula and normalize were tried at single precision, the
precision Direct3D leaves the FPU in (see
`20261203-people-body-scale-word85`). The ratchet failed four scenes:

- two on the frame hash alone;
- one whose people match share fell from its floor of 99.57% to 99.43%;
- one whose people match share fell from its floor of 83.98% to 83.96%.

Since the exact formula matched the captures less well on two scenes
and no better on any, the precision during skinning is probably not
single, or the transform library
(`0x5a8260`) rounds differently from the port's quaternion turn.
Either way, the formula alone is not the gap. The port keeps its lerp.

The install scan finds 301,184 blends, all with interior weights, and
1,359,045 vertex normals in 6,316 meshes. 3,310 of the normals are not
unit length, and some are zero. 1.91 leaves those as they are, while the
port normalizes them (a zero normal stays zero).

## Verification

- New install-free tests:
  - `appearance.rs`: `the_builtin_materials_are_the_originals_table`.
    The lenient-load test now also checks that a built-in override and the
    missing-bitmap fallback are drawn white.
  - `rig.rs`: `a_bones_wiggle_moves_nothing`.
  - `skin.rs`: `blends_mix_the_transformed_vertices`,
    `the_end_weights_keep_or_replace` and
    `an_interior_blend_stays_near_the_originals_arithmetic`.
- `cargo test --release -p sims-people` with `SIMS_INSTALL` unset passes.
- The ratchet (`SIMS_RATCHET`, 28 scenes) reports `ratchet: ok`, and
  `ratchet.txt` is unchanged.

## Residuals

- **Blend arithmetic and normal lengths.** As above. Telling the two
  formulas apart needs a capture of the skinned vertices (or the FPU
  control word inside `0x599bf2`) from the running 1.91.
- **The early exits of `0x58a178`.** The VitaboyFlags bit-8 branch
  (`0x58a1e7` → `0x583559` → `0x58d78a`) and the "nothing changed"
  branch (`0x58a333`) skip the reset to white. A material set before
  such a build keeps its colours. The port draws every person as the
  normal path does.
- **The strict loader.** `Body::load` (character previews and the people
  viewer) still treats a built-in name as a bitmap file name, and draws
  a mesh with no texture name grey. Only `Body::load_lenient`, which the
  lot uses, follows `0x5d41db` and the reset. Sharing that resolution
  between the two is left for a change to the previews.
