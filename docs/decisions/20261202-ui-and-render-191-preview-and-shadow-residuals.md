# UI and render 1.91 preview and shadow residuals

*Decided 2026-12-02.*

- **Status:** Accepted
- **Amends:** `20261202-render-formats-audio-residuals.md`,
  `20261202-ui-preview-thumbnail-dialog-picture-parity.md`
- **Scope:**
  - `crates/sims-ui/{Cargo.toml, src/thumbnail.rs}`
  - `crates/sims-render/src/{depth.rs, assets.rs}`
  - `crates/sims-render/src/assets/{decode.rs, floors_and_pools.rs, headlines.rs, tests.rs}`
  - `Cargo.lock` (one line: `sims-ui` now depends on `sims-render`)

This pass closes the catalog preview hand-offs from the two earlier passes
(#674, #677). The catalog thumbnail now draws what the original's preview
draws (0x43878f): the game's DGRP load, `SPR#` depth companions, the floor
shadow tile, and the second cell's palette. The object headline's fallback
picture now follows the same preview path, and the headline's source rules
are corrected.

Each item is marked **Closed** (ported here, with tests), **Dead**
(verified unreachable in the original) or **Deferred** (with the reason).

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
`crates/sims-game/tests/ratchet.txt` is unchanged, and the 28 ratchet scenes
stay byte-identical. `sims-game` is not touched: `Thumbnails::read` keeps its
signature.

All addresses are Complete Collection 1.91.

## Summary

| Item | Status |
| --- | --- |
| Thumbnail DGRP load (`0x407875`, `0x4079d9`, `0x4079c2`) | **Closed** |
| Thumbnail `SPR#` depth companions (`0x438b63`, `0x4c7213`, `0x4ca62e`, `0x4c27c6`) | **Closed** |
| Preview SPR2 byte 255, alpha cut-off and blend (`0x4bbbc9`, `0x4bbbe4`, `0x4bbc04`) | **Closed**; lot byte 255 Deferred |
| Preview surface and 16-bit depth plane (`0x4e5813..0x4e5844`, `0x4bbbd9`, `0x4ca70a`) | **Closed** |
| Thumbnail floor shadow tile (`0x4389a0..0x438a76`, `0x438cf8`) | **Closed** |
| Second-cell flag (`0x438509`): the pointer palette | **Closed** |
| Mode 2, the 0.8 dim (`0x438513`, +0x36) | **Dead** (confirmed) |
| Headline source rules (`0x4cc3b9`) | **Closed** |
| Headline preview graphic and facing (`0x4e5e58`, `0x457569`, `0x4385b7`) | **Closed** |
| Headline overlap depth and z (#677 residual) | **Closed** |
| Mismatched companion mask's stale colour (#677 residual) | Deferred |
| Forced-depth argument (#677 residual) | **Closed** for previews; Deferred for the lot |
| Headline rendering details (template, shrink, auto zoom, pieces, write-back) | Deferred |

## Decision 1: the thumbnail's sprites (Closed)

The preview (0x43878f) takes each tile's group through the game's loader
(0x407875). The thumbnail now uses `DrawGroup::load` instead of `parse`. A
16-bit group keeps only its type -3 sprites (0x4079d9), and version 20002
carries z (0x4079c2), which 0x438ae4 turns into a rise of `z · (2 << zoom)`.

0x438b63..0x438b78 draws each sprite with `0x4c7213(…, ctx, 0)`. The last
argument (`[ebp+0x24]`) is the forced depth, and the preview passes 0, so
`SPR#` frames take the lot's paths (`decode_drawn`):

- A 501, 503 or 506 colour frame with a depth companion goes through
  0x4c73ce to the depth blitter 0x4ca62e. That blitter draws nothing where
  the companion byte is 255. Other pixels test at the anchor plus `T[byte]`.
- A frame without a companion goes to 0x4c27c6, which neither tests nor
  writes depth.
- An `SPR#` that names no palette (501) draws nothing, as on the lot (see
  #677's 501 palette residual).

SPR2 frames go through 0x4bbab8:

- **Byte 255.** It has no check for byte 255. 0x4bbbc9 reads the signed
  word table at entry 255, one past the 255 entries 0x4ca5af fills, and
  that entry is 0, so the pixel lies at the anchor. The preview used to put
  such a pixel at the far end of the range. It now draws it at the anchor.
  The `SPR#` companion blitter does skip 255 (0x4ca6f2), and
  `decode_drawn` already makes those pixels transparent.
- **Alpha.** A pixel whose 5-bit alpha is 7 or less draws nothing and
  writes no depth (0x4bbbe4, `FAINT`). The preview used to draw it and
  write depth, which could hide a later tile's pixel or shadow.
- **Translucency.** A translucent pixel blends with what is under it
  through the 5-6-5 table (0x4bbc04, `blend565`), one draw at a time.
  0x4e5813..0x4e5821 fill each cell's surface with the cell's colour
  before the draw, so the preview now starts from that colour too, and a
  pixel over the bare cell blends with it. A balloon or dialog picture
  (no cell colour) keeps a translucent pixel's alpha over nothing.

**Depth plane.** 0x4e5839..0x4e5844 fill the depth surface with `0xffff`.
Both blitters add the byte's `T` to the anchor in 32 bits, compare it
signed with the zero-extended word (0x4bbbd9, 0x4ca70a), and write the
low 16 bits (0x4bbbf6, 0x4ca726). The preview now keeps the same 16-bit
plane, so a piece far enough back (seven tiles at the far zoom) whose
depth passes `0xffff` draws nothing, as in the original.

**Lot residual (Deferred).** The lot's SPR2 path (`Depth::sprite`,
`canvas/band_sprites.rs`) still skips byte 255. Porting the anchor reading
there would change lot rendering, and so possibly the ratchet scenes. That
belongs to a `scene` pass with its own ratchet review.

The sprite byte table `T` (0x4ca5af) is now one function,
`sims_render::depth::sprite_byte_depths`. The lot's `Depth::new` and the
thumbnail both use it, so the thumbnail no longer keeps a copy.

## Decision 2: the floor shadow tile (Closed)

0x4389a0 asks the tile's definition for its shadow code (`ecx` = tile
definition, `call 0x4573e7`). -1 means no shadow. With a code, the
measured rectangle grows by the floor diamond (0x4389b3..0x4389e7). When
the call draws (`[ebp+0x28] == 0`, 0x4389ec), the shadow is drawn before the
tile's sprites:

1. **Code.** The code is turned by the facing halved toward zero
   (`cdq; sub; sar`) when that is above 0, through table
   `0x6efcbc[t·256 + code]`. Row 0 of that table is the validity table
   (0x4a3993). Rows 1 to 3 are a memcpy of 0x6f4c70, which 0x53d2fc fills,
   and `[0x6efdcc]` and `[0x6efecc]` keep code 16. So row `t` is
   `shadows::rotate(code, t)`.
2. **Mask.** 0x492b67 returns the context's zoom (+0x20). `[0x6efcb4]`
   leads through 0x4a142c (entry `15 - zoom`) to the per-zoom store, and
   `0x4a3bc3(out, code, 0)` returns the mask from its cache (generated by
   0x4a3cd3, or drawn, via 0x4a3c51). Width and height come from floor
   sprite `(zoom - 1) · 0x100`. The lot's tile draw asks the same store
   through the same function (0x4ae8eb..0x4ae916). `sims-render` now
   exposes `shadow_mask_in(floors, zoom, code)`, which `Assets::shadow_mask`
   also uses, and `definition_shadow_code(iff, definition)`.
3. **Draw.** The draw is `0x438cf8(x - (8 << z), y - (4 << z), &mask,
   0x28, w, h)` into the preview's colour buffer (`[0x6f0c1c]`) and depth
   buffer (`[0x6f0c20]`):
   - A pixel is darkened only where its depth word is still `0xffff` and
     `mask byte + 0x28 < 0xff`. The lot's tile draw stops at `0xf8`
     (0x4b11f5); the preview's limit is `0xff`.
   - The new colour is `0x438e6d(pixel, s)`, which goes through the light
     tables 0x6ee348, 0x6eeb48 and 0x6edf48 at `s >> 3` (with 555/565
     conversion via 0x438ed1 and 0x438ef6). That is
     `Light::from_sum(s).apply`.
   - There is no clipping and no depth write.

   The floor sprites fit inside the diamond (`floors.iff`: 0x0, 0x300 and
   0x310 are 31×16; 0x100, 0x320 and 0x330 are 63×32; 0x200, 0x340 and 0x350
   are 127×64).

The port draws each cell's picture on that cell's colour, as the
original's surface is, so a shadow darkens the picture in place:

- Because shadows write no depth, two tiles' shadows compound.
- A later tile's shadow skips an earlier tile's drawn pixels.
- A colour-only `SPR#` pixel leaves the depth empty, so a later shadow
  darkens it too, as on the original's surface.

**A shadow without sprites.** 0x438a71 draws the shadow before 0x438a89
looks at the tile's sprite count. A shadowed tile whose view keeps no
sprites therefore still draws and measures its shadow. A picture is none
only when it has neither sprites nor a shadowed tile.

**Mask size.** 0x438cf8 does not clip. The shipped masks fit their zoom's
diamond (`16 << zoom` by `8 << zoom`), so a larger mask from a modified
`floors.iff` is refused (no shadow) rather than drawn outside the picture.
Each mask is decoded once per zoom and code and shared (`Arc`) between
tiles.

**Budget.** The preview already refused more than 4096 sprites and more
than 4M decoded sprite pixels. Shadowed tiles now count too: a lead with
more than 4096 pieces has no picture, each drawn shadow counts as a
layer, and its mask's pixels count toward the pixel budget. A malformed
file with thousands of empty, shadowed pieces cannot make the preview do
unbounded work. No shipped object comes near these limits.

**Where the masks come from.** `Thumbnails` reads
`GameData/floors.iff` once, the first time a thumbnail casts a shadow. It
finds the file through `sims_content::Install::detect(index.root)`. Without
the file the diamond is still measured but nothing is drawn. Hosts and
tests can supply the file with `Thumbnails::set_floors`, which also drops
the items already rendered with the old masks, so they are read again.
`shadow_mask_in` refuses zooms other than 0 to 2, so no other zoom wraps
onto a valid tile's ID.

**Balloons and dialogs stay shadow-free.** 0x4e5306 passes no mode to
0x4384c8, so `object_pictures` draws with no shadow and no pointer palette.

## Decision 3: the second cell's flag (Closed)

0x4384c8 builds its draw context at `ebp-0x9c`. 0x4b4324 zeroes it, and
0x4b455f sets its light (+0x48) to 1.0. The mode argument then sets:

- **Mode 1:** `mov [ebp-0x67], al` at 0x438509, which is context +0x35.
- **Mode 2:** context +0x36 = 1 (0x438513).

The blitters read +0x35 through 0x4b44f5 (at 0x4c1b82 for SPR2, 0x4c7763
for `SPR#`, and 0x4c8279). They check the flags in this order: +0x37
(+0x820), +0x38 (blocked, +0xa20), +0x35 (the pointer palette, +0x620),
then +0x36 (light × 0.8 via `[0x6f0180]`). The port's equivalent of the
pointer palette is `sims_render::canvas::tint_pointed`.

0x4e57a6 sets `[ebp-0x50] = 0`, and when the cell index `[ebp-0x10]` is 1
it sets mode 1. So **the second (highlighted) cell draws the object
through the pointer palette**, as an object under the pointer does on the
lot. The shadow byte comes from 0x457574. The shadow tile reads the light
tables, not the palette, so both cells' shadows match. The mode changes no
measure, so the second cell takes the first cell's zoom.

**Mode 2 is dead.** The callers of 0x4384c8 are only:

- 0x4e533a (dialog: no mode);
- 0x4e58c4 (thumbnail: mode 0 or 1);
- 0x4e5e58 (headline: mode 0, shadow 0).

Nothing passes mode 2, so +0x36 is never set. This confirms #677's
"0.8 dim dead" finding. #677's scan for writes to +0x36 missed this one,
because it is relative to `ebp`, but it is unreachable.

## Decision 4: the headline picture (Closed)

0x4cc3b9 loads an object's headline picture. Its only rendering call is at
0x4cc509:

1. It requires `[esi+0x24] == 1`, a definition, and graphics (0x457588: a
   group/master ID or a graphics count). Without graphics there is no
   picture. The port used to fall through to other sources.
2. It loads `BMP_ catalog + 2000` into +0x30 and `catalog + 4000` into +0x34
   (0x5a5752). If global 0x6f2a3c is set, or **either** bitmap is missing
   (0x4cc44f..0x4cc493), it clears both, loads the global UI templates
   9000/9001 (0x5a578d), and renders both with 0x4e5cff. So the object's
   own pictures are kept only in pairs. The port used to take each one
   alone.
3. It **never reads `BMP_ catalog_id`.** The port's "catalog thumbnail
   fallback (0x4e5d3b)" misread 0x4e5cff's colour key, which is the first
   pixel of the *target* bitmap. That fallback is removed.

0x4e5cff renders through `0x4384c8(definition, 0x457569 preview graphic,
…, mode {0, shadow 0}, zoom 0 = auto)`. The headline fallback therefore now:

- draws the group for **OBJD word 75** (the preview graphic), wrapped as
  0x438954 wraps it, instead of the lead's first group;
- faces `(default direction + 4) % 8` with `idiv`'s sign (0x4385b7), takes
  bit `1 << (facing & 31)` and sign-extends a 16-bit group's direction byte
  (0x40794e);
- takes **only** the first view with that bit at the zoom (0x407847). The
  port's two fallback views, "any view at the zoom" and "the first view",
  are removed;
- draws its parts as the preview draws one tile. Each part is raised by z
  times `2 << zoom` (0x438ae4). The nearer pixel is kept by its depth bytes
  (every part shares the tile's anchor, so `T[byte]` against 0 orders
  them), and a tie goes to the later part. A colour-only `SPR#` part
  neither tests nor writes depth. This closes #677's "headline fallback
  depth" residual: the original's headline goes through 0x4384c8's depth
  path;
- applies the SPR2 rules from Decision 1: byte 255 at the anchor, and a
  translucent pixel over a drawn one blended through the 5-6-5 table.
  Over nothing a translucent pixel keeps its alpha, because the template
  colour the original draws on is not modelled (see the residuals below);
- gives no picture when a part's rise is not a 32-bit whole number
  (`sims_render::depth::sprite_rise`, shared with the thumbnail), alone or
  with other parts, instead of overflowing.

Every part shares one anchor, so the parts' depths stay within the
table's range, and the 32-bit compare orders them as the original's
16-bit plane does.

Because only exact views count now, misses are more common. A miss is kept
(`headline_misses`) after its one file re-read, so the IFF is not reparsed
every frame. `set_headline_picture` (the person-portrait path) clears it.
A file that cannot be read keeps no miss and is tried again next time, as
the lot's file reads are.

### Headline residuals (Deferred)

- **Template and shrink.** 0x4e5cff fills a 200 by 200 surface with the
  target's first pixel and sets depth to `0xffff`. It renders with auto
  zoom, shrinks with `0x4e5aee(surface, size, 0xc8, rect)` and blits over
  the UI templates 9000/9001, for each of the two targets. The port renders
  at the camera's zoom onto a transparent square and resizes by nearest
  neighbour. Porting this needs those templates in `sims-render` and the
  thumbnail's shrink there. That is a rendering-path change for
  `crates/sims-render/src/scene/headline.rs`, and it would move ratchet
  pixels wherever a fallback headline is on screen.
- **Multi-tile pieces.** 0x43878f enumerates a lead's pieces (0x438bbc),
  but the headline fallback draws the lead's group only.
- **Write-back.** 0x4cc5d7..0x4cc627 writes the rendered `BMP_`s back into
  the object file, with ID `(i + 1) · 2000 + catalog` and tag `BMP_`. The
  port caches in memory instead.
- **0x6f2a3c.** This global (0 in our captures) would force the rendered
  path. The port does not model it.

## Decision 5: #677's other residuals

- **Mismatched masks (Deferred).** The original's colour row buffer is not
  reset between rows. Where a companion has depth but the colour frame has
  no pixel, it draws the colour left over from an earlier row. The preview
  shares the lot's decode (`decode_drawn`), so both draw nothing there.
  Shipped masks match exactly, so this stays as #677 left it.
- **Forced depth.** The preview's argument is 0 (0x438b78), so the preview
  is fully modelled (Closed). The lot's callers that pass non-zero stay
  unmodelled, as #677 says (Deferred).

## Other notes

- **Colour depth.** The original's preview surface is 16-bit. Mask shading
  converts through 555/565 tables. The port shades 8-bit colours through
  `Light::apply`, which gives the same 16-bit result widened back to
  8 bits. The template colours are already 565-derived. Sprites in the
  thumbnail stay 8-bit until area sampling, as before.
- **New dependency.** `sims-ui` now depends on `sims-render` (`path =
  "../sims-render"`, the same way `sims-game` names it). `Cargo.lock`
  changes by that one line.

## Tests

`crates/sims-ui/src/thumbnail.rs`:

- DGRP load: a type filter test, and a 20002 z test (a 4-row rise at
  zoom 1).
- `SPR#` 503 companions: byte 255 is transparent, the depth order holds, a
  colour-only `SPR#` draws without depth, and 501 draws nothing.
- The second cell is `tint_pointed` and the first cell is not.
- Shadow:
  - shading is limited to mask bytes + 0x28 < 0xff (214 shades, 215 does
    not);
  - only empty-depth pixels are shaded, and the shadow lies under the
    tile's sprite;
  - `Light` matches;
  - both cells are darkened;
  - with no file, the diamond is measured but nothing is drawn.
- Shadow rotation: facing 2 turns the code once, while facings 1 and -1 do
  not.
- Two tiles' shadows compound on the background, but not on an earlier
  tile's sprite.
- `FloorShadows` loads once, and `set_floors` works.
- SPR2: byte 255 lies at the anchor, alpha 7 or less draws and writes
  nothing, and a translucent pixel over a drawn one blends.
- Translucent pixels blend with the cell colour one draw at a time; with
  no colour they keep their alpha.
- The 16-bit depth plane: byte 255 seven tiles back draws nothing; six
  tiles back it draws.
- A wild or NaN z, or more than 4096 pieces, gives no picture.
- `set_floors` drops shadowed items, and `shadow_mask_in` refuses zoom 3
  and 256.
- A shadowed tile with no sprites still draws its shadow, and a mask larger
  than the diamond is refused.

`crates/sims-render/src/assets/tests.rs`:

- Headline view selection: dir 6 → bit 4, with no fallback views.
- Preview facing and preview group, and the 16-bit sign extension.
- The headline takes its pictures from the preview graphic, and its own
  `BMP_`s only in pairs.
- The headline's depth order, SPR2 byte 255, translucent blend (and its
  alpha over nothing), z rise, and a wild z alone or with another part.
- A headline miss is kept until a picture is set.

## Gates

- `cargo fmt --all -- --check`
- `cargo clippy --release --workspace --all-targets -- -D warnings`
- `cargo test --release -p sims-ui -p sims-render -p sims-game`, with the
  private captures unset and set
- `SIMS_RATCHET`: 28 of 28 scenes byte-identical; `ratchet.txt` untouched
- `Saved::FORMAT == 18`, `PROTOCOL_VERSION == 12`, no `$TMPDIR` leaks
- `python3 scripts/check_repository.py --history HEAD`: 0 violations

## Review

**Round 1** (independent, read-only) found one P1, four P2s and two P3s.
All were fixed:

- **P1:** the headline's z rise could overflow and panic. It is now held
  to 32 bits.
- **P2:** SPR2 byte 255 lies at the anchor (0x4bbbc9 has no check). Fixed
  in both previews; the lot's skip is Deferred (Decision 1).
- **P2:** SPR2 alpha 7 or less and translucent blending. Fixed.
- **P2:** an oversized mask could draw outside the picture, and masks were
  cloned per tile. Masks are now bounded by the diamond and shared.
- **P2:** a headline miss re-read the object file every frame. Misses are
  now kept.
- **P3:** a shadowed tile without sprites drew nothing (0x438a71 draws it
  before 0x438a89). Fixed.
- **P3:** the type-filter test could pass without filtering. Strengthened.

**Round 2** (independent, read-only, the last allowed) found no P0, one
P1, four P2s and three P3s. All were fixed:

- **P1:** shadowed tiles with no sprites escaped the render budget, so a
  malformed file could make the preview do unbounded work. Tiles, shadows
  and mask pixels now count (Decision 2, "Budget").
- **P2:** stacked translucent pixels over the cell were composited with
  straight alpha, not the 5-6-5 table one draw at a time. The preview now
  draws on the cell's colour, as 0x4e5813..0x4e5821 do (Decision 1).
- **P2:** the headline turned a lone translucent pixel opaque. It now keeps
  its alpha (Decision 4).
- **P2:** the preview's depth plane accepted depths past `0xffff`. It is
  now 16 bits, as the original's is (Decision 1, "Depth plane").
- **P2:** an unreadable file became a permanent headline miss. It is now
  tried again (Decision 4).
- **P3:** `set_floors` left stale thumbnails, `shadow_mask_in` let a wild
  zoom wrap onto a valid tile, and a single part with a wild z still drew.
  All fixed (Decisions 2 and 4).
