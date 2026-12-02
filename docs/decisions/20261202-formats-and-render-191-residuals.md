# sims-formats and sims-render 1.91 residuals: 20002 z, SPR# byte order, FAMh, split-tile rooms, the speech picture

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-formats/` (`sprite.rs`, new `family_history.rs`,
  `family_file.rs`, `lib.rs`, tests) and `crates/sims-render/`
  (`lot.rs`, `scene/{objects,floors,walls}.rs`,
  `build_preview/roof_layer.rs`, `assets/{decode,headlines,objects,walls,
  tests}.rs`, new `assets/preview.rs`).
- **Amends:** the residuals of `20261202-render-formats-audio-residuals.md`
  (#677), `20261202-ui-and-render-191-preview-and-shadow-residuals.md`
  (#684), `20261202-content-and-people-191-parity.md` (#685) and
  `20261202-antics-dgrp-and-spr-191-alignment.md` (#687) named below.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. The screenshot
ratchet's 28 scenes are unchanged, `ratchet.txt` included.

## Summary

| Item | From | Verdict |
| --- | --- | --- |
| `DrawGroup::parse` reads 20002's z | #677, #687 | Fixed |
| `SPR#` byte order comes from resource flag `0x10` | #677, #687 | Fixed (`LegacySpriteSet::load`) |
| `SPR#` versions 500 to 999 | #677 | Fixed (`load`) |
| `SPR#` with no palette word, or a negative one | review | Fixed (`GlobalCLUT.pal`) |
| 506's extra pass | #677 | Verified; Deferred (no 506 ships) |
| Mismatched masks | #677, #684 | Verified; Deferred (no shipped set has one) |
| `FAMh` record layout | `family_file.rs` | Verified; typed `FamilyHistory` |
| Split-tile room: diagonal and camera rotation | #685 | Fixed (`Lot::room_at`) |
| Floor shadow, pool and pond light at the view tile's centre | #685, review | Fixed |
| Speech picture: template, shrink, auto zoom, pieces | #684, #677 | Fixed (`assets/preview.rs`) |
| 0x6f2a3c | #684 | Verified dead |
| Person speech picture fallback | new | Fixed (none in 1.91) |

## Decision 1: `DrawGroup::parse` and 20002's z (Fixed)

The 16-bit loader 0x4078b8 reads the z float when the version is at least
20001 (`cmp 0x4e21` at 0x4079c2), so a 20002 sprite is 16 bytes in the
file, like 20001's. #677 left `DrawGroup::parse` reading 20002 without z,
as the old `.antics` encoder wrote it; #687 made that encoder write z.
`parse` and `load` now read the same bytes and differ only in which
sprites they keep (`load` keeps type −3, 0x4079d9).

Callers: `sims-render` and `sims-ui` read groups with `load`. `parse` is
used by `sims-antics` (its verifier and tests), on groups its encoder
wrote, which carry z since #687, and by `sims-formats`' own tests, whose
exact-length fixture now gives 20002 its z.

## Decision 2: `SPR#` byte order and versions (Fixed)

The loader 0x4c154e reads every word natively and never checks the byte
order. The byte order is settled when the resource is fetched:

- The sprite cache 0x4c8e0d fetches an `SPR#` with the swap callback
  0x4c8f63 (`push 0x4c8f63` before `call [eax+0x38]` at 0x4c8e5a), and an
  `SPR2` with none (0x4c8ecc).
- The resource get 0x41d7a1 → 0x41d2fb runs the callback on a load from
  disk when bit `0x10` of the resource's flags is clear (0x41d3a7: `mov al,
  [esi+4]; shr eax, 4; not al; test al, 1`), then sets `0x10` (0x41d3c0).
  The flags are the resource map entry's when the map is used (0x41b7f1,
  0x41b813) and the chunk header's otherwise (0x41c597).
- The callback swaps the version, then the count, the palette word when
  the version is 502 or more, each offset, and each frame's four rectangle
  words (0x47300b). The word after the rectangle and the row bytes are
  never swapped; a long row's length is always big-endian (0x4ba5bf).
- Every load that draws goes through 0x4c8e0d (the parser's only two
  callers are inside it, 0x4c8e94 and 0x4c8f08; the preload loop passes
  the callback too, 0x4c7128). The two loads that pass no callback
  (0x4c4f75, 0x4c570e, the wall catalogue) read only the chunk's label.

So a set is big-endian exactly when its resource lacks `0x10`; the
version word plays no part. The loader also rejects no version: below 502
there is no palette word, 501 and 503 split their frames in halves and 506
in fifths, and every other version has no companions. Below 500 the cache
reports no frames (0x4c8deb), and above 999 the draw takes the set for an
`SPR2` (0x4c1a0c).

`LegacySpriteSet::load(data, resource_flags)` reads a set this way, with
versions 500 to 999. `sims-render` reads every `SPR#` through it, with
`Iff::resource_flags` (walls, wall shapes, masks, wall depth, object wall
shapes, headline sprites, object sprites). `LegacySpriteSet::parse(data)`
keeps its version-word guess and 501 to 506, for callers without the
flags (`sims-ui`'s thumbnail and `sims-antics`, both out of scope).

The install's 1,984 `SPR#` chunks agree with their flags (1,764 504, 6
502 and 3 505 little-endian with `0x10`; 195 502 and 11 503 big-endian
without), so no shipped picture changes byte order.

**The global palette.** A set below 502 has no palette word, and a
negative word names none; both draw with the game's global palette
(0x4c158b..0x4c15d5: `[0x6e48bc]+0x14`, with a reference taken). Any other
word names the `PALT`, and a missing one fails the load (0x4b8c4e,
0x4c15c5). The global palette is read once at start-up from
`GameData/GlobalCLUT.pal` (0x4140b2..0x4140d8 → 0x4b9100). If it starts
"BM", both bitmap headers (14 and 40 bytes) read whole, and the bit count
is 8 (0x4b920d..0x4b9262), it is the bitmap's colour table: the used
colours, or 256 for 0, as blue, green, red and a spare byte right after
the headers (0x4b916e..0x4b91b5). Otherwise the file is rewound (0x4b9283)
and read as 256 entries of red, green and blue (0x4b91b9..0x4b91fd). The
install's is the plain table, 768 bytes.

The port drew nothing for these sets. 834 shipped sets have the word −1
(831 504, 3 505): the wall shapes and depth sets of `walls.iff` (87),
which the port decodes with its own fixed palettes, and door and window
sets, 37 of which the door files' draw groups name.
`LegacySpriteSet::uses_global_palette` tells them apart;
`sims-render` reads `GlobalCLUT.pal` into `Assets` and decodes such a
set with it (`decode::legacy_palette`) for object sprites, headline
sprites, wall patterns and trims. Without the file they draw nothing, as
before. Both forms are ported, reading at most the headers and 256
four-byte entries. A table cut short, or a bitmap count that is not
positive, gives no palette (the original keeps what its stack held); a
count past 256 takes 256 (the original's buffer holds 256).

## Decision 3: 506's extra pass and mismatched masks (Verified, Deferred)

- **506.** `[0x6f0189]` is the anti-aliasing setting, on in a normal lot
  render (first-run default 0x4e6fdc, preset 0x4e6f04, options byte 15 at
  0x4e6556; the off-screen lot snapshot clears it at 0x4b2e9d and restores
  it at 0x4b303d). The two branches after 0x4c74f8 are alternatives, not
  two passes. With it on (0x4c7599), a 506 frame i is drawn once more,
  colour from frame 2n + i, depth from 3n + i and alpha from 4n + i,
  blended per pixel through 0x49a423 (0x49a895 flipped) with no alpha
  cut-off and depth written even at alpha 0. With it off (0x4c7512) the
  pass is opaque, colour 2n + i and depth 3n + i. No 506 set ships, so the
  pass is not ported. #677's "second and third passes" is corrected here.
- **Masks.** The companion blitter (0x4ca62e, flipped 0x4ca78f) decodes the
  colour row into a 136-byte buffer (0x6f0c28) that is never reset, and the
  row decoder (0x4ba3d4) only advances over a transparent run. A pixel
  whose colour is transparent but whose depth is not draws the stale byte
  at that column from an earlier row or sprite; a depth byte of 255 draws
  nothing (0x4ca6f2). `decode_drawn` draws nothing there. All 11 shipped
  503 sets (66 frame pairs) have identical masks and rectangles, so this
  stays Deferred.

## Decision 4: `FAMh` (Verified)

`FAMh` is a family's day-by-day history. The layout is verified both by
its producer (0x429f14) and by the debug dump that labels every column
(0x410fb7):

- **Container.** Byte 0 is the byte-order byte (0x464ec1; nonzero swaps
  raw values only), bytes 4 to 7 the version (little-endian u32; the
  writer stores 1, 0x4107ee), bytes 8 to 11 a tag the reader ignores, byte
  12 the packed flag (0x464860). With the flag set, the body is the packed
  field stream (`field::Fields`, 0x4645a8); without it, raw fixed-width
  values.
- **Body.** A count (32-bit field), then per record 30 values: lot number,
  members on the lot, adult males, adult females, child males, child
  females, workers, object count (16-bit); objects value and architecture
  value (32-bit from version 1, else 16-bit); square footage, house size
  and five lot ratings (16-bit); six budget categories for the day (32-bit
  from version 1, else 16-bit); architecture spending and funds (32-bit);
  romances out and in, friendships out and in, and the family friend count
  (16-bit).
- **Use.** No simulation or interface code reads it. The day turn
  (0x46d412 → 0x429f14) appends a record to a family on its lot, dropping
  the oldest past 1,024 (0x410f98); the cheat console dumps it. The loader
  (0x410305) keeps the raw resource for both `Neighborhood.iff` and `.FAM`
  files, and the writer (0x410696) copies it raw until it has been decoded,
  then writes version 1, packed.

`sims_formats::family_history::FamilyHistory` parses and writes it, with
`push_daily`. The reader takes any count; `parse` refuses one past
`MAX_PARSED_RECORDS` (65,536, 64 times the most the game writes), since a
packed record can be 30 bits and a few megabytes would otherwise ask for
gigabytes of records, and `to_bytes` refuses more than that too, so
whatever it writes parses back; `FamilyFile::parsed_history` decodes a
family file's.
`FamilyFile::history` stays the raw bytes the original copies. The
install's 45 `FAMh` chunks (5 distinct) decode to their last byte and
re-encode byte for byte.

## Decision 5: split-tile rooms (Fixed)

0x467482 finds the room at a point on a tile a diagonal wall splits
(triangle test 0x467515..0x46767f):

- The point is first turned into the camera's view (0x47bc1f, by the
  object draws at 0x4ab652 and 0x4aa35f): with x the port's x, in-tile
  `(fx, fy)` becomes `(15 − fy, fx)`, `(15 − fx, 15 − fy)` and
  `(fy, 15 − fx)` at rotations 1 to 3. The tile is turned back to the lot
  (0x434f58), and the first half's triangle forward (0x467586:
  `((t − rot − 1) & 3) + 1`, 0 kept).
- On a descending wall the point is in triangle 2 only when `fx + fy > 16`
  (`ja` at 0x4675f1), else 4; on an ascending wall in triangle 3 only when
  `fx > fy` (`ja` at 0x46762c), else 1.
- The first half is taken when its turned triangle is the one wanted, or
  0; otherwise the second (0x467636..0x467642).

In lot terms, a point is in triangle 2 when `fx + fy` is at least 17, 15,
14 or 16, and in triangle 3 when `fx − fy` is at least 1, 2, 0 or −1, at
rotations 0 to 3. `sims-people`'s `split_light` (#685) is the same math.

`Lot::room_at` used the lot frame at every rotation and, on the diagonal
itself, took whichever half came first. `first_half_holds` now decides as
above, and `room_at`, `light_at`, `room_light_at` and `room_fraction_at`
take the camera rotation: object lights and floors and walls pass it; the
roof clip in `build_preview` passes 0, as a shape test. The floor shadow
and the pool sample the light at the view tile's centre (0x434c98 builds
`tile << 4 | 8`; the call at 0x4ada8b..0x4adaa9 sets the tile's light),
and so does the pond (0x4aef73..0x4aef90): in lot terms (8, 8), (8, 7),
(7, 7) and (7, 8) at rotations 0 to 3.

No shipped object stands on a split tile in the ratchet's houses (house
5: 3 split tiles, 0 of 245 objects; house 69: 4, 0 of 292; house 96: 6,
0 of 995), and the floor and wall sample points are at least 2
sixteenths from every threshold, so no scene moves.

## Decision 6: the speech balloon's object picture (Fixed)

The speech balloon's picture of an object (0x4380f3 → 0x4cc6a3 →
0x4cc3b9) is the object's own `BMP_` pair when it has one. Otherwise:

- 0x4cc4a8 and 0x4cc4cf load two templates (UI bitmaps `0x2328` and
  `0x2329`, 16 and 32 pixels square, white throughout), and 0x4cc509 calls
  0x4e5cff with them.
- 0x4e5cff reads the fill colour from the first template's first pixel
  (0x4e5d3b). For each template it fills a 200 by 200 surface with it and
  its depth with `0xffff` (0x4e5dd4, 0x4e5df8), draws the object with
  0x4384c8(definition, preview graphic, 200, 200, &rect, &{0, 0}, 0), and
  shrinks the result into the template (0x4e5aee with the template's size
  as the cell; blitted at 0x4e5ed1, clipped).
- Zoom 0 is auto zoom: 3, then 2, the first whose margins on the surface
  are both at least 3 (0x4386e6..0x4386f4), else 1. The camera's zoom plays
  no part. A zoom that draws nothing leaves the rect empty, which fits, so
  it is kept: an object with a zoom-2 view and no zoom-3 view stays white.
  A zoom past the port's budget (a side over 2,048 pixels, too many
  pieces or decoded pixels, or a z with no 32-bit rise) is
  `preview::Zoomed::Oversized`: the original would measure a rect wider
  than the surface, so auto zoom steps down past it like any picture
  that does not fit.
- A sprite whose rectangle is empty is passed over (0x438ad6, 0x4643b2);
  an `SPR#` of version 999 has one (0x4c8d71).
- 0x4e5aee grows the picture's rect to the cell, squares it and clips it,
  and calls 0x4ba778 with the scale `cell / width`, at most 1, as a
  single-precision float. 0x4ba79c is a two-pass filtered resize: the
  output is the ceiling of each side times the scale (so 150 pixels into
  32 gives 33, and the blit clips one), each axis's scale is the output
  over the input, and each output pixel takes the cubic `(2t − 3)t² + 1`
  over `|t| < 1`, widened by `1 / scale`, of the source pixels around
  `i / scale`, mirrored at the ends (0x4babeb), the weights summed to 1.
  Rows go across into a 5-6-5 picture, then its columns down; each pixel
  is unpacked with its low bits 0 (0x438ef6), its sums kept as
  single-precision floats, rounded by adding a half and cutting, and
  packed by its top bits (0x4bb479). FPU control words: ceiling
  0x6da974 (round up), floor 0x6da970 (round down).
- 0x43878f draws the lead and its pieces (0x438bbc), each at its own tile
  (0x43183c), with a 16-bit depth plane.
- The template is never colour-keyed: 0x49b994 tests the key only when bit
  1 of `[bmp+0x28]` is set, which only SetColorKey (0x5dfd3a) sets, and
  none of these loaders call it. The picture is opaque throughout.
- When nothing is drawn the rect stays empty (0x4387a1), 0x4e5aee returns
  null, and the white templates are kept (0x4cc641 returns true).
- `0x6f2a3c` is written only at 0x4ef265, behind a developer command-line
  switch (0x5d660d). It is not modelled.

The port took the camera's zoom, drew only the lead's sprites on a
transparent square and resized it nearest-neighbour; with no view it
drew nothing. `assets/preview.rs` now ports the preview render the
thumbnail in `sims-ui` already models (`render_object_zoom`, auto zoom,
`fit`), without the shadow and the pointer palette, and the resize
(`resample`); `speech_template_picture` draws it on the white template.
`sims-ui`'s copy stays as it is (it takes the resize to be an area
average and passes over a zoom that draws nothing); a later pass can
switch it to these functions.

A person's picture is `BMP_` 2005 at zoom 2 or 2006 at zoom 3 (0x4e915d,
0x4e9260). Without it the original renders the 3-D portrait (0x4e9223);
it has no other bitmap to fall back to. The port resized 2004, 2002, 2001
or 2000 instead; `headline_picture` now returns None, and `sims-game`
draws its portrait. Every installed character has both bitmaps.

1,644 objects with graphics are leads; 475 have no `BMP_` pair and take
the drawn picture. No ratchet scene shows a speech balloon with a picture.

## Tests

- `sims-formats`:
  - `a_20002_group_reads_z_like_20001_in_both_readers`;
    `dgrp_exact_length_fixtures_for_all_supported_versions` gives 20002 its
    z.
  - `a_loaded_set_takes_its_byte_order_from_the_converted_flag`,
    `a_loaded_set_takes_any_version_from_500_to_999`,
    `a_negative_palette_word_takes_the_global_palette`.
  - `family_history` unit tests (the empty and mixed vectors, version 0,
    raw in both byte orders, a negative, too large or past-the-bound count,
    every truncation, the 1,024 cap, the writer's bound) and the install census
    `every_installed_family_history_round_trips`.
- `sims-render`:
  - `first_half_holds_matches_the_lot_frame_thresholds_everywhere` (every
    fraction, rotation and first triangle against the table above),
    `split_tiles_take_the_half_the_view_puts_a_point_in`.
  - `a_one_pixel_object_is_drawn_on_an_opaque_white_template`,
    `both_speech_pictures_take_the_auto_zoom_whatever_the_camera`,
    `a_speech_picture_with_nothing_drawn_is_solid_white`,
    `a_speech_picture_without_a_zoom_3_view_stays_white`,
    `a_multi_tile_previews_piece_is_offset_by_its_tile`,
    `a_preview_passes_over_a_version_999_sprite`,
    `a_shrunk_picture_takes_the_cubic_filter_across_its_neighbours` (a
    black column 15 of 64 darkens outputs 7 and 8 of 32 by a quarter),
    `a_shrunk_picture_filters_down_its_columns_and_mirrors_at_the_edge`
    (the vertical pass, and a black row 1 taken twice by output row 0),
    `a_shrink_can_come_out_a_pixel_past_its_target` (150 into 32 gives
    33), `a_zoom_past_the_picture_budget_steps_down_like_one_that_does_not_fit`,
    `a_persons_headline_is_only_its_zooms_portrait`; the earlier
    preview tests now call `render_object_zoom`.
  - `an_spr_without_a_palette_word_draws_with_the_global_palette`,
    `the_global_palette_file_is_a_plain_table_of_256_colours` (also a
    table starting "BM" without 8 bits a pixel),
    `an_8_bit_bitmap_global_palette_reads_its_colour_table`.

## Residuals

- **`sims-ui`'s thumbnail** reads `SPR#` with `LegacySpriteSet::parse`,
  without the global palette, and keeps its own preview render and area
  average; switching it to these functions is a `sims-ui` pass.
- **506's pass and mismatched masks** (Decision 3).
- **The day's `FAMh` record.** `sims-vm`'s day turn does not append it and
  `sims-sim`'s save does not re-encode it; the format now supports both.
- **Resize precision.** The original sums on the x87 at its default
  precision and stores single-precision floats; the port computes each
  step in double precision and stores single, which can differ in a last
  bit of a sum. A 1-pixel-wide rect never settles in the original's mirror
  loop (0x4babeb); it cannot arise here, since the rect is grown to the
  template's 16 or 32 pixels, and the port takes its only pixel.
- **Split-room light precision.** The pool, pond and object paths take
  a split tile's room light as `Lot::light_at`'s byte, while the original
  hands the room's float on (0x467674) to the light setter, so a room at
  0.999 can round up to full light here. `sims-render` keeps room light
  as bytes throughout; carrying the float is a shading pass of its own.
- **Unswapped label reads.** If a wall-catalogue read without the callback
  left a resource cached, a later get would skip the swap (0x41d309). Every
  shipped wall set is little-endian, so this cannot show.

## Roadmap

Closes the hand-offs above. No roadmap item opens.
