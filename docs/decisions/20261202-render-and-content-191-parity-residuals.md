# Render and content 1.91 parity residuals

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-content/src/import_wardrobe.rs`
  - `crates/sims-content/tests/integration/cc_resilience.rs`
  - `crates/sims-render/src/assets.rs`
  - `crates/sims-render/src/assets/{decode.rs, headlines.rs, tests.rs}`
  - `crates/sims-render/src/scene/objects.rs`

This pass checks the open `sims-content` and `sims-render` backlog items
against the current code and the 1.91 disassembly. Each item is marked
**Closed** (ported here, with tests), **Already Ported** (the code already
matches the original) or **Deferred** (with the reason).

There are no public API changes. `Saved::FORMAT` stays 18 and
`PROTOCOL_VERSION` stays 12. `crates/sims-game/tests/ratchet.txt` is
unchanged, and the 28 ratchet scenes stay byte-identical. Every change below
affects only inputs that the shipped data does not contain, so no shipped
pixel and no shipped catalog changes.

All addresses are Complete Collection 1.91.

## Summary

| Item | Status |
| --- | --- |
| Luminous sprite flag `0x4` | Already Ported |
| Blit row-skip, SPR2 sprites | Already Ported |
| Blit row-skip and depth, SPR# v501/503/506 sprites with a depth companion | Deferred |
| Object-preview fitting (signed facing, measured union, preview graphic) | Deferred (`sims-ui`) |
| Dialog object picture (120×120 preview vs 45×45 icon) | Deferred (`sims-ui`) |
| Sprite pick view bounds (`scene +0x70..+0x7c`) | Already Ported (now verified) |
| Built-in avatar materials (`0x5d41db`) | Already Ported (diffuse); ambient Deferred |
| Notification text colours (`0x4ff31a`) | Already Ported; one overhead kind Deferred |
| Numbered catalog open order | **Closed** |
| Graphic id out of range draws nothing (in-world) | Already Ported |
| Graphic id interval in 16-bit signed words, base group 0 | **Closed** |
| DGRP view direction bitmask | **Closed** |
| `SPR#` before `SPR2` | **Closed** |
| Preview wrap to graphic 0 (`0x438954`) | Deferred (`sims-ui`) |

## Decision 1: a numbered catalog reads its plain twin first (Closed)

`0x5c1f62` loads one catalog entry. It is called from `0x5c1c65` (at
`0x5c1d67`, `0x5c1e44` and `0x5c1ebe`), which the startup resource load
(`0x59e380`) calls with the entry's identity.

- It first opens `dir\name.ext` (`0x5c1fbc`, `call 0x5c22f0`). On success it
  sets the kind and name (`0x5c3562`, `0x5c3553`) and returns 0.
- Only if that fails, and the identity is not `0x80000000` (`0x5c1fff`), does
  it build `_<id>_name.ext` (`0x5c200f..0x5c2049`) and open that
  (`0x5c2074`). It then records the identity (`0x599e7d`).

So a `_17_Clothes.bcf` entry whose `Clothes.bcf` twin sits in the same
directory reads the twin. Before this change, `resources_with_dir` read the
numbered file.

**In the port.** `resources_with_dir` still lists and deduplicates entries
by (name, identity) as `0x5c11d6` does. For a numbered entry, the new
`numbered_source` resolves the file through `MountedFiles::lookup_by_key`,
which is case-insensitive like the file map. It tries, in order:

1. the plain `name.ext`;
2. the decimal-formatted `_<id>_name.ext` (`0x5c2022`).

It skips a candidate that is listed but cannot be read, as the original
moves on when an open fails. When neither resolves, it keeps the file the
listing found. That file differs from the formatted name only when the ID
is spelled differently, such as `_007_`, which the original would fail to
open; the port reads it. Every wardrobe and avatar-registry caller goes
through this function.

**Tests.**
- `cc_resilience::numbered_catalog_reads_its_plain_twin_first` covers
  three cases:
  - a plain twin plus a numbered file yields only the plain suit;
  - a numbered file alone still yields its own suit;
  - `_17_` wins over a zero-padded `_00017_` of the same ID.
- `numbered_catalog_reads_itself_when_its_plain_twin_cannot_be_opened`
  covers a plain twin that cannot be opened (mode 000). The numbered suit
  still loads. The test is skipped when running as root.

**Shipped data.** A scan of the Complete Collection install, both loose
files and FAR members, found no numbered `.bcf` or `.cmx`.

## Decision 2: object graphic selection (Closed / Already Ported)

### DGRP view: direction bitmask, first match (Closed)

`0x407847` selects a draw group's view by testing the direction's bit
(`shl esi, cl; test [view+0xc], esi`), comparing the zoom
(`cmp [view+0x10], zoom`), and taking the first view that matches.

`load_group_cached` compared the direction with `==`. It now tests
`v.direction & direction != 0`. Shipped views each hold a single bit (1, 4,
16 or 64), so shipped pixels do not change.

**Test.** `dgrp_view_matches_the_direction_bit_and_the_first_match_wins`
covers two cases:
- a `0x55` view serves all four directions;
- a `0x05` view ahead of a `0x04` view wins for direction 4.

### `SPR#` before `SPR2` (Closed)

`0x4c8e0d` looks up the sprite id's `SPR#` (`0x4c8e64`) before its `SPR2`
(`0x4c8ed4`). `load_group_cached` tried `SPR2` first. It now tries `SPR#`
first. An `SPR#` that is present but unreadable now draws nothing rather
than falling through to the `SPR2`.

`assets/headlines.rs` already looked up `SPR#` first. Only one shipped id has
both chunks, and no drawable range references it.

**Test.** `dgrp_sprite_prefers_spr_legacy_over_spr2_of_the_same_id`.

### Graphic id interval and base group 0 (Closed)

- `0x43790d` skips an object's draw when its first draw group (OBJD word 3)
  is 0.
- `0x45768a` builds the group list from word 3 up to word 3 + word 4 − 1 in
  16-bit signed words (`add si, bx; dec esi; cmp bx, si; jg`). The list is
  empty when the last id is below the first.
- `0x45764f` returns null for a graphic (data word 0) that is below 0 or past
  the end (`jl`, `jae`). The in-world draw (`0x4378bc`) then draws nothing,
  which the port already did.

The port had used `u16` arithmetic with `checked_add`. The new
`scene::objects::graphic_group` follows the signed interval and the base-0
skip. The two differ only on malformed definitions.

One divergence is kept on purpose. The original's loop never ends when the
last id is `0x7fff` (its `inc` wraps). The port treats that as an ordinary
range.

**Tests.** The `graphic_group_tests` module covers:
- in-range and out-of-range picks;
- base 0;
- wrap below the first id (base 32000 with count 1000, and a count of −1);
- negative ids;
- a last id of `0x7fff`.

## Decision 3: luminous flag and blit row-skip

### Luminous flag `0x4` (Already Ported)

- The DGRP loader `0x4078b8` stores the sprite flags at `+0x1c`
  (`0x407a3f`).
- The draw path (`0x437b34` → `0x4c7213`) tests `and eax, 4` at `0x4c72c3`
  and calls `0x4b44d7(1)`, which sets the context's `+0x34`.
- `0x4b4499` then lights the sprite at `[0x666748]` (1.0) instead of the
  room light.

The port matches. `decode.rs` sets `luminous: s.flags & 4 != 0`, and
`scene/objects.rs` gives luminous parts full light. Both shipped in #596.

### Row-skip (Already Ported for SPR2; Deferred for the SPR# depth path)

SPR2 sprites draw through the `0x4c1a0c` blitters, which skip no rows. The
port's SPR2 path (`canvas/draw.rs`, `depth.rs`) matches.

The row-skip exists only on the SPR# path. At `0x4c738b..0x4c73b6`, versions
501, 503 and 506 (`0x1f5`, `0x1f7`, `0x1fa`) that have a depth companion
take `0x4c73ce`. That calls `0x4ca62e`, or `0x4ca78f` when flipped
(`0x4c74b1`). Those blitters skip a row only when no fill run wrote to it
(AL from `0x4ba49f`). The row buffer's margins are pre-filled
(`0x6362c0`), so the skip changes output only on malformed data.

**Deferred: SPR# depth companions.** The port draws every SPR# part colour
only (`legacy_no_depth`). Shipped data has 11 SPR# v503 chunks whose second
half holds depth frames. They are on controller/marker objects, one
wall-mounted object and one counter-top object. Porting them needs:

- the chunk version and frame count, which live in `LegacySpriteSet` in
  `sims-formats` (outside this pass);
- `0x4ca62e`/`0x4ca78f`'s compare and write against the 16-bit depth buffer
  (`[0x6f0c1c]`/`[0x6f0c20]`), measured against the native renderer;
- v506's extra passes after `0x4c74f8`.

This is a separate change. Any visible shipped object it touches would also
change ratchet pixels.

### Luminous residuals (Deferred)

- `0x437a9f` dims an object to 0.8 (`[0x6f0180]`) when object `+0x114` flag 8
  is set. Its VM source is not traced, and `sims-vm` is outside this pass.
- The old-format DGRP loader drops entries of type −3 (`0x4079d9`). This
  belongs in `sims-formats`.

## Decision 4: object previews and the dialog picture (Deferred to `sims-ui`)

The preview fitter `0x4384c8` draws at `0x43878f`. Its callers are
`0x438622`, `0x4386ad` and `0x438763`.

- **Signed facing.** Facing `r` is the truncating remainder of
  `(dir + 4) idiv 8` (`0x4385b7`, stored at `0x4385c9`). The view bit is
  `1 << r`, and the x86 shift uses only the count's low five bits.
  - When `dir + 4` is a negative multiple of 8 (such as −4 or −12), `r` is
    0 and the bit is `0x01`.
  - Any other negative `dir + 4` gives `r` in −7..−1, so the bit is
    `1 << (32 + r)` (bit 31 for −5). No shipped view holds it.

  `sims-ui`'s `thumbnail.rs` uses `rem_euclid`. No shipped direction is
  negative.
- **Measured union.** The union rectangle, the caller's zoom, the non-lead
  return value 1 and the output rectangle all match. One case differs: when
  nothing measures at zoom 3.
- **Preview graphic.** The preview picks OBJD word `0x96` (`0x457569`), not
  word 3. An index at or past the count (word 4) wraps to graphic 0
  (`0x438954..0x43895d`). A negative index passes through to `0x45764f`,
  which returns null, so nothing is drawn. `thumbnail.rs` always uses the
  base graphic, which differs for 164 shipped objects.
- **Tile shadow.** `0x457574` (`!(OBJD[0x98] & 1)`) adds a tile diamond and
  shadow (`0x4389a0..0x438a71`, `0x438cf8`). It is not modelled.
- **Lookup order.** `thumbnail.rs` still tries `SPR2` before `SPR#`.

**Dialog picture.** `0x436279` reads the icon mode as `(op7 >> 1) & 7`. For
modes 0 and 2 with an object that is not a person, `0x436408..0x436533`:

1. makes a 125×127 surface (`push 0x7f; push 0x7d`);
2. fills (0, 0, 120, 120);
3. draws the object with the preview fitter at 120×120
   (`0x4cbb8d` → `0x4e52e4` → `0x4e5306` → `0x4384c8`).

A person uses the 45×45 portrait (`0x4e9753`). The message box tests for 45
(`0x2d`) at `0x52466e`. `sims-ui`'s `dialog/load.rs` draws the 45×45 icon
for every object.

All of these belong in `crates/sims-ui`, which this pass does not touch.

**Headline picture (`sims-render`, Deferred).** `assets/headlines.rs`
differs from the original in four ways:

- it uses facing = direction, without the +4;
- it uses the camera zoom with an any-view fallback;
- it adds a catalog-bitmap fallback;
- it resizes nearest-neighbour.

The original (`0x4cc3b9`) tries the catalog's BMP at +2000/+4000, then UI
bitmaps 9000/9001 (`0x4cc4a2..0x4cc4de`, `0x4e5cff`). It fills 200×200 with
the template's (0, 0) pixel, fits with `0x4384c8` and shrinks through
`0x4e5aee`. What follows `0x4cc510` is not yet traced, so the full path
cannot be ported faithfully here, and its ratchet impact is unmeasured.

Two parts were fixed here, following review:

- **View selection.** The fallback's preferred view now matches the
  direction bit, as `0x407847` does. It draws the view it selects through
  the new `decode::view_parts`, so a later multi-bit view or a mask-0
  fallback view is drawn rather than missed. The test is
  `headline_fallback_draws_the_view_it_selects`.
- **Extreme coordinates.** The fallback now computes each part's
  rectangle once, in `i64`, and uses it for both the bounds and the
  compositing. A sprite at `y = i32::MIN` used to saturate in one and not
  the other, which indexed past the canvas. In-range coordinates give the
  same pixels as before. The test is
  `headline_fallback_draws_a_sprite_at_the_edge_of_the_coordinates`.

## Decision 5: sprite pick view bounds (Already Ported, now verified)

Three functions write the scene's view bounds. Each rotates the corners
(0, 0), (s−1, 0), (s−1, s−1), (0, s−1) through `0x434f58` (table
`0x6de86c`) and stores min/max x at `+0x70`/`+0x74` and min/max y at
`+0x78`/`+0x7c`:

- the constructor `0x478fef`;
- set size `0x4778fc` (at `0x478026`);
- set rotation `0x4791a6` (at `0x47925c`).

The pick `0x4aa713` tests `[+0x70] + 1 <= x <= [+0x74] − 1`
(`0x4aa787..0x4aa7b5`, and the loop at `0x4aa940..0x4aa968`).

`crates/sims-vm/src/pick.rs`'s `inside` keeps 1..size−1 after turning the
tile back, which is equivalent. Its doc comment still says "unverified".
Updating it is left to a `sims-vm` change.

Two residuals remain:

- **Nit.** The original narrows the tile to `i8` before the test. The port
  does not. This differs only for coordinates outside a lot.
- **Follow-up.** `crates/sims-audio/src/ambience.rs` uses
  `VIEW_TILES = 1..=62` where the original uses the same scene bounds
  (`0x570d05..0x570d2a`).

## Decision 6: built-in avatar materials (Already Ported; ambient Deferred)

`0x5d41db` matches a material name case-sensitively and fills a 0x50-byte
material record: diffuse, ambient, specular and emissive colours, then
power. `sims-people`'s `builtin_material_rgba` already carries every name's
diffuse with exact `f32` bits. Its callers already apply the `"default"` and
`"Flesh"` fallbacks (`0x5d1486`); see
`20261130-people-render-world-person-outfits.md`.

**Ambient (Deferred).** Three of the original's built-in names have an
ambient colour different from their diffuse. The port has no ambient
material term.

When a person's tint flags clear, `0x5a1a8f` resets every mesh material to
diffuse 1, ambient 1, specular 0 and emissive 0 (`0x5a1abb..0x5a1bdb`).
That makes the built-in ambient short-lived at most.

No shipped mesh names any of those three materials. The ambient term is
left for a lighting-model change.

## Decision 7: notification text colours (Already Ported)

`0x4ff31a` is the start-up initializer of the interface's global 16-bit
colour table, called once from `0x4ef4d7`. It writes each entry from an
(r, g, b) triple, for example:

| Global | Colour |
| --- | --- |
| `0x6f2a90` | (0xa6, 0xb4, 0xb4) |
| `0x6f2a94` | (0xc3, 0xcd, 0xcd) |
| `0x6f2a98` | white |
| `0x6f2a9c` | (0, 0xff, 0xff) |
| `0x6f2aa0` | (0x40, 0x5d, 0x5f) |
| `0x6f2aa4` | navy (0, 0, 0x52) |
| `0x6f2ab0` | green (0, 0xca, 0x39) |
| `0x6f2ab4` | magenta |

`sims-ui` already reads these globals wherever the original does.

The legacy "person notification" styles are the overhead box's kinds
(`0x4a69aa`):

- **Money.** Green `[0x6f2ab0]` on navy `[0x6f2aa4]` (`0x4d34f7`).
- **Number.** Magenta on black (`0x4d356a`).
- **Sound kind (Deferred).** Yellow (0xff, 0xcb, 0x17) on black
  (`0x4d3516`).

`sims-ui`'s `overhead.rs` already draws money and number. It omits the
sound kind because the port's tick refuses it. That kind is a `sims-vm`
and `sims-ui` change.

## Review

**Round 1** (`gpt-6.2-sol`, high) found no P0 or P1. All four of its
findings are fixed above:

- **P2.** The headline fallback re-selected its view by mask.
- **P2.** An unopenable plain twin hid the numbered file.
- **P3.** A padded numbered ID won over the canonical spelling.
- **P3.** The ADR's preview facing and wrap statements were wrong.

**Round 2** (`gpt-6.2-sol`, high) found no P0 or P1. Two findings are fixed:

- **P2.** The headline fallback could panic on extreme coordinates.
- **P3.** The ADR's negative-facing rule was still imprecise.

Two P3s remain as residuals:

- **The reserved ID.** A listed `_-2147483648_name.ext` parses to the
  sentinel `0x80000000`, so the port treats it as plain and reads it as
  listed. If it comes before `name.ext` in the file map, it also
  deduplicates that twin away. The original tries the plain name first
  whatever the prefix. Fixing this means tracking whether a prefix was
  stripped separately from its value. No shipped or plausible file uses
  that prefix.
- **Probe reads.** `numbered_source` checks that a plain or formatted
  candidate is readable by reading it whole, and it does so for every
  resource type `resources_with_dir` lists. That includes textures, whose
  callers use only the name. The read happens only when a numbered entry
  has a twin, which shipped data never has. A cheaper check (open
  without reading) belongs with a change to `Resource` in `index.rs`.
