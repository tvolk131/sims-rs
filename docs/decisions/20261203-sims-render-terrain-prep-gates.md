# sims-render: the grass's tile-preparation gates (rim, highlight, sprite grass)

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-render/src/grass.rs`: `Ground` (highlight ends, rim
    flag), `highlight_palette_of`, `TerrainFlags`, `Grass::with_flags`,
    `Grass::forced`, `Grass::palette`, and the gate pass in `Grass`'s
    builder
  - `crates/sims-render/src/scene/bands.rs`,
    `crates/sims-render/src/scene/floors.rs`: a tile's palette now comes
    from `Grass::packed_palette(view)`
  - tests: `grass.rs` unit tests, and
    `scene/tests/placement.rs::a_flagged_grass_tile_draws_in_its_highlight_color`
- **Follows:** `docs/legacy-mining-audit.md` item 7 ("Terrain-preparation
  gates") and its table row for `0x49cf02..0x49d237`

Everything here was read from the 1.91 image (`sims-image-00400000.bin`,
base `0x400000`), from the disassembly only. This ADR claims no new
live-capture coverage. No pinned hash changes: the ordinary grass and
every preset but one are drawn exactly as before, and the ratchet's 28
scenes stay hash-exact.

## 1. Where the gates sit

The grass object's vtable is `0x6683c0`. Its slot 5, `0x49ce09`,
prepares one tile before the tile is drawn (`0x49dacd`, `0x49d280`) and
its blades are drawn (`0x49d8fb`). In order, it:

1. clears the highlight mode `+0x37c` (`0x49ce3b`). If the build tools'
   terrain-flags map exists (`[0x6e5810]`), it reads the tile's byte and
   sets `+0x37c` to 1 for bit 0, or else to 2 for bit 1
   (`0x49ce42..0x49ce72`). The map is indexed by the tile's view
   coordinates, the same ones this function receives. Those coordinates
   are rotated back only when the lot's own arrays are read (`0x48d346`
   negates the rotation).
2. stops unless the tile is one of the lot's inner tiles, 1 to the size
   less 2 from the least view corner (`[lot+0x70]+1 ≤ x ≤ [lot+0x74]-1`,
   and the same for y with `+0x78` and `+0x7c`; `0x49cecc..0x49cefc`).
   The port's terrain pass draws only these tiles
   (`scene/floors.rs`, `inner`).
3. sets the four corner grass colors `+0x360..+0x363`
   (`0x49cf02..0x49cfb3`):
   - if `+0x37c ≠ 0`, every corner is `+0x37c − 1`;
   - otherwise, if `+0x8d ≠ 0` and the tile is on the rim, every corner is 0;
   - otherwise each corner is the average of the four tiles around it
     (`0x49cd43`, already ported).
4. stores the grass value `+0x368` and the variation `+0x364`, then
   runs the sprite-grass gate on `+0x81` (`0x49cfd9..0x49d0d4`,
   section 5).
5. works out the blade count (`0x49d0da..0x49d237`, already ported,
   including the wall-flags `&0x30` gate at `0x49d14b`).

The audit called the corner values "shades", but they are grass colors.
The vertex shades are not touched here.

## 2. Which presets set the flags

The setters `0x4c4648` calls (`Ground::of`), and the grass's constructor:

| Setter | `Ground` | `+0x8d` (rim) | `+0x8c` | Highlight ends `+0xbc/+0xc0`, `+0xc4/+0xc8` |
|---|---|---|---|---|
| constructor `0x49c0e3` | (none) | 0 (`0x49c26a`) | 0 | overwritten by every setter |
| `0x49e1ba` | `Grass` | 0 (`0x49e21c`) | 0 | `14d525/001400`, `fe242e/140000` |
| `0x49e229` | `Sand`, `SandAfterDark` | 0 (`0x49e288`, `al = 0`) | 0 | same as `Grass` |
| `0x49e2aa` | `Snow`, `SnowAfterDark` | 0 (`0x49e2f3`) | 0 | `0/0`, `fe242e/140000` |
| `0x49e323` | `Blue` | **1** (`0x49e379`) | 0 | `ffffff/ffffff`, `fe242e/140000` |
| `0x49e388` | `Dim` | 0 (`0x49e399`) | 1 | `5a645a/181a18`, `2e3030/141614` |
| `0x49e3f3` | `Autumn` | 0 (`0x49e40b`) | 0 | `b47832/502819`, `fe242e/140000` |

None of the setters writes `+0x81`. Only the constructor writes it,
storing 0 (`0x49c1e0`, `bl` from `xor ebx, ebx` at `0x49c10c`). See
section 5.

The highlight is per tile and comes from the caller, not from a preset.
The rim gate therefore applies only on `Ground::Blue`. That preset was
already ported for its palette and sun (`Ground::latitude` reads the
same `+0x8d`).

## 3. The rim gate (`+0x8d`)

`0x49cf26..0x49cf6d`. The relative place is
`rel = (x − [lot+0x70], y − [lot+0x78])`, stored as signed bytes at
`0x49ce93..0x49cea1`. The tile is on the rim when

`rel.x ≤ 1 || rel.y ≤ 1 || rel.x ≥ [lot+0x10] − 2 || rel.y ≥ [lot+0x10] − 2`

and then all four corners are 0. The comparisons are `jle` against 1
and `jge`/`jl` against `size − 2`, and `[lot+0x10]` is the lot's size
(`0x4791cf`). Because step 2 has already kept only
`1 ≤ rel ≤ size − 2`, the rim is the ring of inner tiles at `rel` 1 or
`size − 2` on either axis. That ring is symmetric, so it is the same
set of lot tiles at every rotation. The test checks all four rotations.

Color 0 is the brownest grass color, which for `Blue` is its
`0x14148c` ends. The rim changes only colors. The shades, the blade
counts and where the rim tiles' blades fall are unchanged, but the
blades take their color from the same corner colors, so they too are
drawn in color 0.

## 4. The highlight gate (`+0x37c`)

- **Source.** The map at `[0x6e5810]` is a 64 × 64 byte array. The build
  tools allocate it lazily (`0x490ce8`, under the debug name "terrain
  flags") and free it (`0x490da2..0x490dbf`). They mark rectangles in it
  (`0x4910d5..0x491153` replaces the low two bits with the tool's bits;
  `0x49122e` sets bit 2). The grass reads only bits 0 and 1.
- **Colors.** A flagged tile's corners are all `mode − 1`, so 0 or 1.
- **Palette.** Both draw paths pick `+0x78` instead of `+0x70` when
  `+0x37c ≠ 0` (`0x49dad8`, `0x49d28b`). `+0x78` holds the two palettes
  built at `0x49cc06` and `0x49cc22` from the preset's `+0xbc/+0xc0` and
  `+0xc4/+0xc8`. They are built by the same routine (`0x49e6cf`), with the
  same 128 shades and dither, as each of the 32 ground palettes.
  `highlight_palette_of` lays them out as a `Palette` (rows 0 and 1, then
  row 1 repeated). It is cached like `palette_of`, so the draw code is
  unchanged.
- **Shades.** The tile keeps its own vertex shades, so a highlighted
  tile still shows the terrain's light.
- **Blades.** `0x49d8fb` returns at once when `+0x37c ≠ 0`, so a flagged
  tile draws no blades. Its blade count is still worked out (step 5 runs
  regardless). The next tile's split-floor carry therefore sees the same
  count as without the flag. The port keeps `Grass::blades` (the counts)
  and makes `tile_blade_info` and `Grass::blades(view, …)` return nothing
  for the tile.

**Caller hook.** The map belongs to Build Mode's tools, which
`sims-render` does not own. `Grass::with_flags(lot, camera, detail,
&TerrainFlags)` takes it, in view coordinates, as the original indexes
it. The scene paths still build their grass with `Grass::with_detail`:
`cache.rs:858` (cached under `GrassKey`), `scene/entry.rs:171` and
`scene/painting.rs:100`. Their output is therefore unchanged. Wiring a
live tool's flags in needs a `RenderOptions` or scene input. The flags
would then have to join `GrassKey`: `RenderOptions` is `Copy`, so a map
cannot ride on it as it stands. This is left for whoever ports the
terrain tools' state. `build_preview`'s terrain overlay is a separate,
approximate tool preview, and this change does not alter it.

## 5. The sprite-grass gate (`+0x81`): verified, not ported

`0x49cfd9..0x49d0d4`. When `+0x81 ≠ 0` and the tile's **grass value**
`+0x368` (from `0x48d346`, the same value the blade count reads; not
the terrain height) is at least −97 (`cmp eax, -0x61; jl`), the function
picks `+0x36c`:

- If the tile has a floor (`0x4862ed` reads the level's floor array,
  a 16-bit id per tile), `+0x36c` is 0 unless the wall flags have
  `&0x30`. In that case `+0x36c` is not
  written, so it keeps the previous tile's value.
- Else, if `0x49296a` is non-zero, `+0x36c` is 0.
- Else, if byte 3 of the fourth argument, less 4, is greater than its
  byte 1, `+0x36c` is 0.
- Else `+0x36c` is chosen by the grass value: 1 below −49, 2 below 15,
  3 below 47, and 4 from 47 up.

Otherwise `+0x36c` is 0.

**None of this can be seen in 1.91.**

- `+0x81` is the setting `fEnableSpriteGrass`. The settings dump at
  `0x49c730` prints it with `"%s = %s;\n"`. That is the only reference
  to the name, so no loader reads it by name.
- No writer of `+0x81` exists beyond the constructor's 0. This was
  checked in three places:
  - the setters;
  - every `+0x81` byte write in the image whose base was just loaded from
    the terrain's grass pointer `[terrain+0x18]`, where both constructions
    store the grass (`0x4c3dbf`, `0x4c3fae`);
  - the grass vtable `0x6683c0`.
- Nothing in the image reads `+0x36c` from the grass. The draw paths
  `0x49dacd`, `0x49d280` and `0x49d8fb` never touch it. The image's other
  `+0x36c` references belong to unrelated objects.

Porting the gate would add code with no reachable effect, so it is
recorded here and not ported. The audit's "terrain ≥ −97" is the grass
value ≥ −97.

## 6. Ordinary grass is unchanged

- `Ground::Grass` and every other preset but `Blue` leave `+0x8d`
  clear, so no rim applies. `Ground::rimmed` is true for `Blue` alone,
  and a test checks that.
- Without `TerrainFlags`, no tile is highlighted. `Grass::forced` is
  empty, and every tile's palette is the same `&'static` as
  `palette_of(ground)` (pointer-equal in the test).
- `palette_of`'s rows are built by the same arithmetic as before, now
  through `shades_between`. The existing palette tests and the ratchet
  check the bits.
- With `SIMS_INSTALL` and `SIMS_RATCHET` set, all 28 scenes report
  `ratchet: ok`, and `ratchet.txt` is untouched.

## Residuals

- **Wiring the tool flags** into the scene's grass (section 4, caller
  hook).
- **`Blue` lots in captures.** No ratchet scene shows the one preset
  the rim changes. The rim follows the disassembly but has not been
  compared against a capture.
- **Stale corners off the inner tiles.** The original leaves an outer
  tile's `+0x360..` as the last prepared tile left them. Such tiles are
  never drawn, so the port computes them as before.
