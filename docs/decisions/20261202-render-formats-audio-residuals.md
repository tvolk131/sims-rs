# Render, formats and audio 1.91 parity residuals

*Decided 2026-12-02.*

- **Status:** Accepted
- **Amends:** `20261202-render-and-content-191-parity-residuals.md`
- **Scope:**
  - `crates/sims-formats/src/{sprite.rs, legacy_sprite.rs}`
  - `crates/sims-render/src/assets/{decode.rs, headlines.rs, tests.rs}`
  - `crates/sims-render/src/canvas/image.rs` (comment only)
  - `crates/sims-audio/src/ambience.rs`
  - `crates/sims-audio/tests/integration/ambience.rs`
  - `crates/sims-game/src/game/shell_state.rs` (one call site)

This pass closes the cross-crate items that the render and content parity
pass left open. Each item is marked **Closed** (ported here, with tests),
**Dead** (verified unreachable in the original, so nothing to port) or
**Deferred** (with the reason).

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
`crates/sims-game/tests/ratchet.txt` is unchanged, and the 28 ratchet scenes
stay byte-identical.

All addresses are Complete Collection 1.91.

## Summary

| Item | Status |
| --- | --- |
| 16-bit DGRP sprite type filter (`0x4079d9`) | **Closed** |
| 16-bit DGRP z float from 20001 up (`0x4079c2`) | **Closed** |
| `SPR#` versions 501 and 506 parsed; version and byte order exposed | **Closed** |
| `SPR#` 501/503/506 depth companions (`0x4c738b..0x4c73ce`, `0x4ca62e`, `0x4ca78f`) | **Closed** |
| `SPR#` depth path row-skip | **Closed** (no visible effect; see below) |
| `SPR#` 506 second and third passes (`0x4c74f8` on) | Deferred |
| Ambience view bounds (`0x570d05..0x570d2a`) | **Closed** |
| 0.8 object dim (`0x437a9f`) | **Dead** |

## Decision 1: the game's DGRP load (Closed)

The loader `0x407875` sends versions below 20003 (`0x4e23`) to `0x4078b8`
and the rest to `0x407eca`. The 32-bit path matches the port's existing
reader. The 16-bit path differs from the file layout in two ways:

- Each sprite reads its type word into `[ebp-0x14]`, then id, frame, flags
  (`[+0x1c]`), x and y. The z float follows when the version is at least
  20001 (`cmp 0x4e21` at `0x4079c2`, reader `0x464a5a`). So 20002 carries a
  z, like 20001.
- A sprite is kept only when its type is −3 (`0x4079d9`; kept sprites are
  appended by `0x407b44`). The others are read and dropped.

The earlier ADR described this filter backwards ("drops entries of type
−3"). It keeps them and drops the rest.

`DrawGroup::parse` stays the file layout, because the `.antics` round trip
writes type 0 for 20000 to 20002 and `crates/sims-antics/` is out of scope.
The new `DrawGroup::load` reads the chunk as the game does, and
`sims-render` (`load_group_cached` and the headline fallback) now uses it.
`LOADED_SPRITE_TYPE` (−3) names the kept type.

**Shipped data.** The Complete Collection install holds DGRP versions 20004
(20848 chunks), 20001 (246), 20003 (74) and 20000 (19), and none at 20002.
The 16-bit chunks have entry types −3 (7692 entries) and −5 (180). Every −5
entry sits in DGRP 128 of 15 files and names sprite id 0 at frame 1280. No
file has an `SPR#` or `SPR2` with id 0, so the port already drew nothing for
them. No shipped pixel changes.

**Tests** (`sims-formats`, `sprite.rs`):

- `a_loaded_group_keeps_only_type_minus_three_sprites`: a 20001 group of
  types −3, −5 and 0 loads to the −3 sprite only, with its z, frame and x;
  `parse` keeps all three; 20000 filters the same way.
- `a_loaded_20002_group_reads_z_like_20001`: `load` reads 16-byte 20002
  sprites with their z; `parse` still reads 12-byte ones.
- `an_spr_frame_with_a_depth_companion_draws_with_depth` (`sims-render`)
  also loads a 20000 group whose −5 and 0 entries draw nothing.

Both new `sims-formats` tests fail on the old code. The old reader has no
`load` and kept every sprite.

## Decision 2: `SPR#` versions and depth companions (Closed)

### Parsing (`0x4c154e`)

The version is the first word (`[+0x20]`), in either byte order. Below 502
(`0x4c158b`) there is no palette word; the draw uses the default palette
(`[0x6e48bc]+0x14`). The directory reader `0x4c18e3` reads frame offsets from
+8 for 501 and from +0xc otherwise.

The frame tables then depend on the version:

| Version | Colour frames | Tables |
| --- | --- | --- |
| 501, 503 (`0x4c1702`) | n / 2, cut toward zero | colour at +0xc, depth at +0x10 (frames n/2 on) |
| 506 (`0x4c162b`) | n / 5 | five tables at +0xc, +0x10, +0x14, +0x18 and +0x1c |
| others | n | colour at +0xc |

The accessors are `0x4c19b1` (colour), `0x4c19c8` (depth), and `0x4c19d9`,
`0x4c19ea` and `0x4c19fb` (the 506 tables at +0x14, +0x18 and +0x1c).

`LegacySpriteSet::parse` now accepts 501 to 506 and reads no palette word
for 501. New methods:

- `big_endian()`. `decode.rs`'s `legacy_spr_frame_left` used to re-derive
  the byte order from the raw version word and now uses this.
- `colour_frames()`.
- `depth_frame(index)`: the companion of a colour frame, for 501, 503 and
  506.
- `decode_drawn(data, index, palette)`: the colour frame as the object draw
  sees it. When there is a companion, the frame's depth bytes are the
  companion's raw bytes, row by row from its top left and cut to the colour
  frame's size, with 255 where it has none. A pixel whose depth byte is 255
  is made transparent, since the depth blitter draws nothing there. That
  keeps every consumer of the frame, the headline fallback included,
  consistent with the in-world draw. `flags` then gets bit 2, the bit an
  SPR2 frame with depth sets. An index past the colour frames is an error.

`legacy_sprite.rs` gained `decode_indices`, which decodes a frame's raw
bytes through the same run decoder as `decode_frame`. The run decoder now
writes to a sink (check, RGBA or raw indices). The check pass before an RGBA
decode still validates palette indices, so a bad index fails before the
RGBA buffer is allocated and before any later malformed row is reported.

### Drawing (`0x4c7213`)

A version above 999 is SPR2 and goes to `0x4c1a0c`. For `SPR#`:

- The depth flag `[ebp+0x24]` is the caller's argument OR "the depth frame
  is not null" (`0x4c72af..0x4c72c0`).
- With no depth the draw goes through `[0x6c75f4]` (`0x6f0ac4`) and
  `0x4c7848`. That is the port's `LegacyColorSprite` (`0x4c27c6`).
- With depth, versions `0x1f5`, `0x1f7` and `0x1fa` (501, 503, 506) take
  `0x4c73ce`, which calls `0x4ca62e`, or `0x4ca78f` when flipped (`[ebp-0x64]
  & 1`, `0x4c74b1`). Any other version goes through `[0x6c7634]`
  (`0x6f0ae0`) and `0x4c7848`.

`0x4ca62e`, per row:

1. Decode the depth row (decoder B, `[ebp-0x94]` is the depth frame) into a
   row buffer kept filled with `0xff`.
2. If no fill run wrote to that row (AL ≠ 1), skip one colour row
   (`[A+0xc](1)`) and go on. This is the row-skip.
3. Otherwise decode the colour row (decoder A, buffer `0x6f0c28`). For each
   x in the clip range, with `d` the depth row's byte:
   - `d == 0xff` draws nothing;
   - the pixel depth is `T[d]` (`0x6f0cb0`, the `i16` table `0x4ca5af`
     builds) plus the sprite's base depth (`0x49a5d3`);
   - a pixel deeper than the 16-bit depth buffer draws nothing;
   - otherwise the colour is `pal16[colour[x]]` and the depth buffer takes
     the pixel depth.
4. Each depth byte is reset to `0xff` after it is read, and the margins are
   refilled (`0x6362c0`).

That is the port's SPR2 depth-sprite rule (`Depth::sprite`: `w10 + T[b]`,
drawn if not deeper, 255 never drawn). So `view_parts` now builds a `SPR#`
part with a companion through `decode_drawn` and sets `legacy_no_depth` only
when there is no companion. The part then draws as a `DepthSprite` with
`PixelDepthMode::Sprite`, which also covers the flipped blitter, lighting
and luminous parts. The row-skip has no visible effect: a row with no depth
runs draws nothing in either case.

**Shipped data.** The install holds `SPR#` versions 504 (1764 chunks), 502
(201), 503 (11) and 505 (3), and none at 501 or 506. All 11 version 503
chunks are big-endian with 12 frames (6 colour, 6 depth). Nine are on
controller or marker objects, one on a counter-top drink object and one on a
wall-mounted phone line object. In every frame the depth companion's drawn
pixels are exactly the colour frame's: there are no mismatches and no 255
inside the colour mask. Depth bytes range from 144 to 226. Every DGRP
reference to them is to frames 0 to 5, from 20000 groups with type −3.

The ratchet's 28 scenes are unchanged by this.

**Tests.**

- `sims-formats` (`sprite.rs`):
  - `versions_501_to_506_in_either_byte_order_share_the_directory`
    replaces the 502-to-505 test: 500 and 507 are rejected, 501 to 506 are
    accepted in both byte orders, and 501's offsets start at +8.
  - `colour_frames_and_depth_companions_follow_the_version`: n/2 for 501
    and 503 (cut toward zero), n/5 for 506, n otherwise; companions only
    for 501, 503 and 506 and only below the colour count.
  - `a_drawn_frame_carries_its_depth_companion`: the companion's bytes,
    255 where it skips and cut to the colour width; the 255 pixel made
    transparent; flags bit 2; an error for the companion index; a 502 frame
    stays colour only.
  - `a_bad_palette_index_is_reported_before_a_later_bad_row`.
- `sims-render` (`assets/tests.rs`):
  - `an_spr_frame_with_a_depth_companion_draws_with_depth`: a 503 part has
    depth bytes from its companion and `legacy_no_depth == false`; a 502
    part stays colour only.
  - `an_spr_part_with_companion_depth_tests_and_writes_depth`
    (`scene/tests/sprites.rs`): rasterized over an empty depth buffer, the
    companion's column draws and writes depth and its 255 column draws
    nothing; over depth 0 nothing draws.

The version, companion and `assets` tests fail on the old code: 501 and 506
were rejected, the methods did not exist, and every `SPR#` part was colour
only. Two tests guard rather than prove. The palette-order test passes on
the old code too, because its check pass also validated indices; it pins
that the sink refactor keeps that order. The scene test feeds a decoded part
straight to the painter, so it pins the rasterization of companion depth,
not the loader; the `assets` test covers the loader.

**Picking.** The port's per-pixel object IDs (`Canvas::id_at`) are a port
device, and both draw paths write the ID of whatever drew the pixel. The
geometric sprite pick (`0x4aa713`, `sims-game` `pick.rs`) also reads the
depth buffer to place the point. A companion part now writes its depth
there, as the original's blitter does, where the colour-only path left the
depth beneath it. So picking over these parts now starts from the same depth
the original's does.

### Residuals (Deferred)

- **506's second and third passes.** After `0x4c74f8`, when `[0x6f0189]`
  is 0, a 506 frame draws a second `0x4ca62e` pass from the tables at +0x14
  (colour) and +0x18 (depth). Otherwise it does a three-frame blit through
  the runtime pointers `[0x6edeac]`/`[0x6edeb0]` using +0x14, +0x18 and
  +0x1c. The port draws the first pass only. No shipped chunk is 506.
- **501's palette.** A 501 set names no palette, and the original uses the
  default palette (`[0x6e48bc]+0x14`). The port has no default palette, so
  a 501 part still draws nothing. No shipped chunk is 501.
- **Mismatched masks.** The original's colour row buffer is never reset.
  Where a companion has depth but the colour frame has no pixel, it draws
  the colour left over from an earlier row. The port draws nothing there.
  Shipped masks match exactly.
- **Forced depth.** The caller's depth argument `[ebp+0x24]` can also send
  a version 501/503/506 frame with a null companion down the depth path.
  The port does not model the argument.
- **Unreadable companion.** If the companion frame cannot be decoded, the
  port drops the part, while the original would draw what it can.
- **`sims-ui` thumbnails** still read DGRPs with `DrawGroup::parse` and
  `SPR#` frames colour only. `crates/sims-ui/` is out of scope.
- **501's directory lengths.** For 501 the directory loop
  (`0x4c1905..0x4c1933`) copies frame i (all but the last) from the `+8`
  offset table's entry i, but its length is the word at `+0x10 + 4i` minus
  the word at `+0xc + 4i`. In the `+8` table those are entries i + 2 and
  i + 1, so for the second-to-last frame the first word lies past the table,
  in the first frame's bytes. The last frame runs to the end of the chunk.
  The port takes each frame from its offset to the next. No shipped chunk is
  501.
- **Byte order.** The port takes a chunk's byte order from its version word.
  Round 2 of review reports that the original's resource layer decides
  whether to swap from a chunk flag (`0x10`) before `0x4c154e`; this pass
  did not verify that. Shipped `SPR#` chunks agree under both readings,
  since the port decodes all of them.
- **Wall shapes.** `assets/walls.rs` takes the first four frames of a wall
  `SPR#` with `decode_with_palette`. A 501, 503 or 506 wall set, which now
  parses, would hand it depth frames as shapes. Shipped wall sets are not
  those versions.
- **Port-authored 16-bit DGRPs.** The `.antics` encoder
  (`crates/sims-antics/src/encode.rs`) writes type 0 for every 20000 to
  20002 sprite, and writes 20002 without z. The game drops those sprites,
  and so does `DrawGroup::load`. An `.antics` round trip of a shipped
  16-bit group therefore no longer draws in the renderer, which is what the
  original would do with that file. The encoder should keep the type word
  (and `parse` should expose it). That belongs to a `sims-antics` change.
- **Signed 16-bit counts.** The 16-bit loader treats view and sprite counts
  as signed: a count of `0x8000` or more skips that loop (`0x40795f`), and
  loading goes on with the next view. `DrawGroup::load` reads them unsigned
  and rejects such a group as too short. No shipped group has one.
- **Headline fallback depth.** The headline fallback composites a group's
  parts in draw order, with alpha only. It now shares the companion's
  transparency mask, but where two companion parts overlap, the later one
  wins, whereas the scene keeps the nearer pixel. What the original's
  headline picture does here is not traced.
- **Versions outside 20000 to 20004.** The original's dispatcher sends any
  version to one of its two readers. The port rejects them. No shipped chunk
  has one.

## Decision 3: ambience view bounds (Closed)

`0x570d05..0x570d2a` counts a view tile only when
`[scene+0x70] + 1 <= column <= [scene+0x74] − 1` and
`[scene+0x78] + 1 <= row <= [scene+0x7c] − 1`, where the scene is
`[0x6e5528]`. The port used the fixed `VIEW_TILES = 1..=62`.

The scene writes those bounds when it is made (`0x478fef`), resized
(`0x4778fc`) or turned (`0x4791a6`). It turns the lot's corners (0, 0),
(s − 1, 0), (s − 1, s − 1) and (0, s − 1), with s = `[scene+0x10]` (the lot
size), through `0x434f58`. That function uses the table at `0x6de86c`, which
`0x407704` builds for a 64-tile frame:

| Rotation | (x, y) becomes |
| --- | --- |
| 0 | (x, y) |
| 1 | (63 − y, x) |
| 2 | (63 − x, 63 − y) |
| 3 | (y, 63 − x) |

The rotation is stored `& 3` at `[+0x84]`. The bounds are each axis's least
and greatest turned corner.

`VIEW_TILES` was right only for a 64-tile lot. It is replaced by
`ambience::view_bounds(size, rotation)`, which returns both axes' ranges.
The size is the lot's `i16`, so the corner arithmetic cannot overflow.
`ambience::view` takes them as a new argument. `Game::ambience_view`
passes `view_bounds(world.size, camera.rotation)`.

The ambience score's outdoor share now uses the original's tiles on lots
smaller than 64, which changes which ambient sounds play there. The ratchet
scenes are all on 64-tile lots, so they are unchanged.

**Tests** (`sims-audio`, `tests/integration/ambience.rs`):

- `view_bounds_turn_the_lot_corners`: a 64-tile lot is 1 to 62 in every
  rotation. A 32-tile lot is (1..=30, 1..=30), (33..=62, 1..=30),
  (33..=62, 33..=62) and (1..=30, 33..=62) in rotations 0 to 3. Rotation 5
  equals rotation 1.
- `the_view_counts_only_tiles_inside_the_bounds`: on a 32-tile lot turned
  once, only column 33's tiles are asked about and counted. Unturned, none
  are.
- The existing view tests now pass the 64-tile bounds.

Both new tests fail on the old code, which counted 1 to 62 whatever the lot.

`crates/sims-vm/src/pick.rs`'s doc comment, which calls its own equivalent
bound "unverified", is still left to a `sims-vm` change.

## Decision 4: the 0.8 object dim (Dead)

`0x437a9f` is in the object draw. It sets the draw context's +0x35 from
object `+0x114` bit 0. It clears +0x36 when flag 8 is not set (`0x437aa4`).
Flag 0x10 sets +0x38 to 1. All three are restored at `0x437c2a..0x437c39`.

`0x4b44f9` reads +0x36. When it is set, the light is multiplied by
`[0x6f0180]`, which is `0x3f4ccccd` (0.8f). The global struct at `0x6f0150`
(constructor `0x4b457c`) holds 0.8 at +0x30 and 0 at +0x34. The multiplies
are at `0x4c1bab`, `0x4c7788` and `0x4c82a4`.

Nothing ever sets +0x36 to a non-zero value:

- The draw-context constructor `0x4b4324` zeroes `0x1d` dwords and then sets
  +0x36 to 0 (`0x4b4344`).
- The image holds 29 byte and word writes to an offset of +0x36. Besides
  the clear at `0x437aa4` and the restore, none of them target the draw
  context. They write tool tile coordinates, sprite objects, UI records or
  the stack.
- No dword write covers +0x34..+0x37 in the draw code. The hits at
  `0x437465` and `0x4375d8` are compares.

So the dim never applies, and the port correctly has no such term. The
earlier ADR's reading ("dims an object to 0.8 when flag 8 is set") was
wrong: flag 8 only stops the clear of a byte that is always 0.

## Gates

- `cargo fmt --all -- --check`
- `cargo clippy --release --workspace --all-targets -- -D warnings`
- `cargo test --release -p sims-formats -p sims-render -p sims-audio -p sims-game`,
  with the private captures unset and set
- `SIMS_RATCHET`: 28 of 28 scenes byte-identical; `ratchet.txt` untouched
- `Saved::FORMAT == 18`, `PROTOCOL_VERSION == 12`, no `$TMPDIR` leaks
- `python3 scripts/check_repository.py --history HEAD`: 0 violations

## Review

**Round 1** (`gpt-6.2-sol`, high) found no P0 or P1. Fixed:

- **P2.** The sink refactor no longer checked palette indices before the
  RGBA buffer was allocated. The check pass checks them again.
- **P2.** The headline fallback drew pixels whose companion depth is 255.
  `decode_drawn` now makes them transparent.
- **P3.** `depth_frame` and `view_bounds` could overflow on extreme inputs.
- **P3.** The `assets` test stopped before rasterization; a scene test was
  added. The ADR's picking statement was qualified.

Documented as residuals: port-authored 16-bit DGRPs, wall shapes and 501's
directory lengths.

**Round 2** (`gpt-6.2-sol`, high) found no P0 or P1. Its findings are
documented above as residuals or clarifications: the headline fallback's
depth between overlapping parts (P2), signed 16-bit counts, the
guard-only tests, the byte-order flag and the exact 501 length arithmetic
(P3).
