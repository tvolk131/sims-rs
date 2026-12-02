# sims-antics 16-bit DGRP and SPR# 501–506 round-trip through the 1.91 readers

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/ir.rs` (`DgrpChunk`, new `DgrpView` and
    `DgrpSprite`; `LegacySprChunk::big_endian`; `LegacySprFrame::{x, y,
    flags}`)
  - `crates/sims-antics/src/lift.rs` (new `lift_dgrp` and `lift_legacy_spr`)
  - `crates/sims-antics/src/encode.rs` (`encode_dgrp`, `encode_legacy_spr`)
  - `crates/sims-antics/tests/integration/{compiler_and_encoders.rs,
    install_roundtrip.rs}`
  - Constructor updates only, for the new IR fields: `src/art.rs` (one line),
    `src/house.rs` (three lines) and `crates/sims-game/src/open_pack.rs`
    (eight lines; it stages the open pack's wall shapes and base patterns
    through `encode_legacy_spr`).
- **Amends:** the "Port-authored 16-bit DGRPs" residual of
  `20261202-render-formats-audio-residuals.md` (#677).

"The 1.91 readers" are the port's `DrawGroup::load` and `LegacySpriteSet`,
which #677 ported from 1.91; see Residuals for what #677 left unverified.
Nothing outside `sims-antics` changes beyond the constructors above.
`sims_formats::sprite::DrawGroup::parse` still reads the file layout #677 left
it with; the new lift reads the bytes itself. `Saved::FORMAT` stays 18 and
`PROTOCOL_VERSION` stays 12.

## Context

#677 ported 1.91's draw group loader (`0x407875`). The 16-bit versions
20000 to 20002 are read by `0x4078b8`:

- each sprite is a type word, then id, frame, flags, x and y as 16-bit
  words;
- the z float follows when the version is at least 20001 (`cmp 0x4e21` at
  `0x4079c2`), so 20002 carries one, like 20001;
- a sprite is kept only when its type is −3 (`0x4079d9`); kept sprites are
  appended by `0x407b44`, and the others are read and dropped.

Versions 20003 and 20004 are read by `0x407eca` and have no type word.

`encode_dgrp` wrote type 0 for every 16-bit sprite, which 1.91 and
`DrawGroup::load` drop, and wrote 20002 without z. An `.antics` round trip
of a shipped 16-bit group therefore no longer drew. `sims-antics` had no DGRP
lift.

#677 also made `LegacySpriteSet` read `SPR#` versions 501 to 506 in either
byte order (`0x4c154e`): 501 has no palette word (`0x4c158b`), and 501 and
503 keep their second half of frames as depth companions of the first, 506
its second fifth (`0x4c1607..0x4c1702`). `encode_legacy_spr` wrote only
502 to 505, little-endian, with every frame's rectangle at (0, 0) and the
word after it zeroed. `sims-antics` had no `SPR#` lift either.

## Decision

### DGRP: the type word is kept, and 20002 carries z

`DgrpChunk::views` is now `Vec<DgrpView>`, whose `DgrpSprite` holds `kind`,
the 16-bit versions' type word.

- `lift_dgrp` reads the bytes as `0x4078b8` and `0x407eca` do and keeps every
  sprite with its type. Versions 20003 and 20004 lift as type −3
  (`LOADED_SPRITE_TYPE`). A truncated chunk, bytes past the last view, a
  non-finite offset or a version outside 20000 to 20004 are refused.
- `encode_dgrp` writes each 16-bit sprite's type word, and z for 20001 and
  20002. Versions 20003 and 20004 are unchanged.
- What the version cannot store is refused rather than dropped, so that every
  chunk the encoder accepts lifts back to the same IR: z in 20000, object x
  or y below 20004 (any value but +0.0, so −0.0 too), and a type other than
  −3 in 20003 and 20004.
- `DgrpView::from(DrawView)` and `DgrpSprite::from(DrawSprite)` give type −3,
  the type 1.91 draws, so an authored group draws. `art.rs` builds its
  20004 groups through them, and its output bytes are unchanged.

### SPR#: versions 501 to 506 in either byte order

- `LegacySprChunk` gains `big_endian`. Version 501's `default_palette` is
  `u32::MAX`, as `LegacySpriteSet` gives it, and `encode_legacy_spr` writes no
  palette word for it (any other value is refused).
- `LegacySprFrame` gains `x` and `y`, the rectangle's left and top, and
  `flags`, the word after the rectangle that 1.91's draw wrapper skips
  (`0x4c7213`). Shipped frames hold 0 (1,640 frames) or `0x1000` (1,480).
  The rectangle and that word are written in the set's byte order. A long
  row's 16-bit length stays big-endian in both, as the reader takes it.
- `lift_legacy_spr` reads through `LegacySpriteSet::parse` and
  `decode_with_palette` with an identity palette, so each frame keeps its
  raw indices. A depth companion is lifted as the frame it is in the file:
  its pixels are its depth bytes.

### SPR# rows follow the shipped layout

1.91 does not encode `SPR#`, so the row layout below is inferred from the
shipped sets' command structure (run lengths and kinds, no pixel data). These
rules reproduce 757 of the 758 shipped sets byte for byte:

- Rows are written up to their last opaque pixel. No shipped row ends with a
  transparent run; the old encoder always wrote one.
- A segment of one colour (between transparent runs or the row's edges) is a
  literal below 16 pixels and a fill from 16. The 163,843 shipped
  single-colour literals of 3 pixels or more are at most 15 long.
- Inside a mixed segment, a run of one colour from 8 pixels is a fill and the
  pixels around it are literals. Shipped literals hold runs of at most 7
  inside mixed segments; the old encoder filled any run from 3.
- Literals of odd length are padded with a zero; a fill's colour is written
  twice; consecutive empty rows are one command 9 (up to 255).
- A row whose shipped layout would pass the 16-bit row length is written in
  the shorter of two denser layouts: the shipped one with fills for segments
  of one colour from 3 pixels too (a fill's 4 bytes are shorter than any
  literal of 3 pixels or more), or the old encoder's, without its transparent
  tail. A row too long in both is refused. Every row the old encoder could
  write therefore stays writable.
- A set holding more than 16 megapixels over its frames
  (`MAX_LEGACY_SPR_SET_PIXELS`) is refused by the encoder, and by
  `lift_legacy_spr` before it keeps that frame's pixels, so that a
  malformed set cannot make the lift hold gigabytes of pixels. The reader
  limits each frame to 16 megapixels, but not the set.

## Install census

`install_roundtrip` walks every indexed `.iff` resource of the Complete
Collection install in memory:

| Tag | Lifted / attempted | Byte-identical | Versions |
| --- | --- | --- | --- |
| `DGRP` | 21,182 / 21,182 | 21,182 | 20000: 19, 20001: 245, 20003: 74, 20004: 20,844 |
| `SPR#` | 758 / 758 | 757 | 504 (little-endian): 747, 503 (big-endian): 11 |

- Every re-encoded DGRP also loads through `DrawGroup::load` to the same views
  as the shipped chunk. The 16-bit groups' types are −3 (7,680 sprites) and
  −5 (180).
- Every `SPR#` re-encodes to bytes that lift back to the same IR.
- The test asserts that no DGRP or `SPR#` is reader-rejected and that every
  one is compared, at least 20,000 DGRPs and 700 `SPR#`s, the four DGRP
  versions and two `SPR#` kinds above, and at most one `SPR#` not
  byte-identical. The exact counts in the table are those of the reported
  run.
- These counts are of `.iff` resources only; #677's counts (20004: 20,848,
  20001: 246) come from a wider walk.
- Before this change, none of the 758 `SPR#` chunks re-encoded byte for byte
  with the old encoder: 1,480 frames lost their flags word, and every row
  with a transparent tail or a short run differed.

## Open pack

`build` gives 61 of 65 files SHA-256-identical to `cache/track8/v41/pack-final`.
The other four are the wallpapers (`walls/*.wll`), whose `SPR#` chunks
`house.rs` builds through `encode_legacy_spr`:

- every `SPR#` lifts to the same frames before and after, and every other
  chunk but the `rsmp` offsets is byte-identical;
- the files shrink: 65,843 → 41,363, 67,587 → 67,083, 61,150 → 32,734 and
  38,533 → 26,089 bytes.

`sims-game`'s runtime staging of the open pack's wall shapes and base
patterns goes through the same encoder, so its `SPR#` bytes change the same
way, with the same frames.

## Tests

`compiler_and_encoders` (`sims-antics`):

- `dgrp_20000_to_20004_round_trip_with_type_words_and_20002_z`: per version,
  sprites of types −3, −5 and 0 encode with their type words and sprite sizes
  12, 16, 16, 24 and 32; the lift gives back the same IR and bytes; and
  `DrawGroup::load` keeps only type −3 from the 16-bit versions, with z from
  20001 up (20002 included). 20004 keeps its object x and y.
- `dgrp_authored_views_draw_and_unstorable_offsets_are_refused`: a view built
  from `DrawView` is type −3 and loads in 20000 to 20002; z in 20000, x or y
  below 20004 (−0.0 included), a type other than −3 in 20003 and 20004, NaN
  and versions 19999 and 20005 are refused; a stored −0.0 z keeps its sign;
  the lift refuses every truncation, a trailing byte and version 20005.
- `legacy_spr_501_to_506_round_trip_in_both_byte_orders`: five frames that
  use every command (empty rows, transparent runs, fills, odd literals, a row
  over 255 bytes, depth bytes of 255) encode and parse with the version, byte
  order, palette, colour frames and depth companions `LegacySpriteSet` gives;
  the lift gives back the same IR and the encoder the same bytes. In a
  big-endian 503 set (companion frame 2 of 4) and 506 set (frame 1 of 5),
  with other values in the other frames, the companion gives its colour
  frame depth through `decode_drawn`.
- `legacy_spr_rows_follow_the_shipped_layout_and_bad_sets_are_refused`: the
  exact row bytes for a transparent tail, uniform segments of 15 and 16, and
  runs of 8 and 7 in a mixed segment; versions 500 and 507 and a 501 set
  naming a palette are refused; so are frames of 8 and 9 bytes, a long row cut
  inside its 16-bit length and an odd literal without its pad.
- `legacy_spr_edge_frames_counts_past_255_and_long_rows_round_trip`:
  zero-width and zero-height frames; a rectangle past `i16::MAX` refused and
  one just inside kept; 300 empty rows, a 300-pixel transparent run and a
  600-pixel fill, each split at 255; a 30,000-pixel row of 3-pixel segments
  and a 30,800-pixel row of 6-pixel runs inside mixed segments, which only
  fit through the fallback's two layouts; a row too long in any layout
  refused; and a set of two 4096 × 4096 frames refused by the encoder and the
  lift, where one such frame lifts.
- `spr2_v1000_v1001_and_dgrp_versions_roundtrip_and_render` now loads its
  authored groups with `DrawGroup::load`, which drops a type 0 sprite: it
  fails on the old encoder for 20000 to 20002.

`install_roundtrip` asserts the census above (with `SIMS_INSTALL`): every
DGRP byte-identical and loading the same, all but one `SPR#` byte-identical.

## Residuals

- **One `SPR#` set** of the 11 big-endian 503 sets stores an 8-pixel segment
  of one colour as a fill, where every other shipped set writes such a
  segment as a literal. It lifts and re-lifts the same; only its bytes
  differ. Matching it would need a per-row hint in the IR.
- **Authored wall sets are version 503.** `house.rs` (wallpapers) and
  `sims-game`'s `open_pack.rs` (wall shapes and base patterns) author their
  sets as `SPR#` 503, which `0x4c154e` reads as half colour frames and half
  depth companions. Whether 1.91's wall path reads them through that split is
  not traced here, and the port's `assets/walls.rs` takes the first four
  frames (#677's "Wall shapes" residual). Both files are out of scope beyond
  their constructors.
- **501's directory lengths.** 1.91 sizes 501 frame i from the offset words
  of frames i + 1 and i + 2 (#677), so for the second-to-last frame it reads
  a word past the directory, in the first frame's bytes. A 501 set this
  encoder writes is laid out as `LegacySpriteSet` reads it, not as 1.91
  would size it. No shipped or authored set is 501.
- **Byte order.** As #677 records, the port takes a set's byte order from its
  version word; whether 1.91 decides from a chunk flag instead is not
  verified. A big-endian set this encoder writes is big-endian throughout.
- **Diagnostics.** A census failure message names the resource's location,
  as the existing arms of `install_roundtrip` do; no payload bytes are
  printed.
- **`DrawGroup::parse`** in `sims-formats` still reads 20002 without z and
  drops the type words. `sims-formats` is out of scope; `lift_dgrp` does not
  use it.
- **Signed 16-bit counts** (#677): 1.91 skips a view or sprite loop whose
  count is `0x8000` or more. `lift_dgrp` reads the counts unsigned and keeps
  every sprite, as the file stores it. No shipped group has such a count.

## Roadmap

Closes #677's `sims-antics` hand-off. No roadmap item opens.
