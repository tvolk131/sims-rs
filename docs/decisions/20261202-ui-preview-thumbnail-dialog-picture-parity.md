# UI preview, thumbnail and dialog picture parity

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/thumbnail.rs`
  - `crates/sims-ui/src/dialog/{icons.rs, load.rs}`
  - `crates/sims-ui/tests/integration/dialog.rs`

This pass takes the `sims-ui` items that
[the render and content 1.91 pass](20261202-render-and-content-191-parity-residuals.md)
deferred, and checks them against the 1.91 disassembly. They are the
object preview that help balloons, rendered catalog thumbnails and dialogs
draw, and the picture a dialog shows for an object.

Every item is marked **Closed** (ported here, with tests), **Already
Ported** or **Deferred** (with the reason). `crates/sims-render` and
`crates/sims-content` are not touched here. `Saved::FORMAT` stays 18 and
`PROTOCOL_VERSION` stays 12. `crates/sims-game/tests/ratchet.txt` is
unchanged, and the 28 ratchet scenes stay byte-identical.

All addresses are Complete Collection 1.91.

## Summary

| Item | Status |
| --- | --- |
| Preview facing, signed remainder (`0x4385b7..0x4385c9`) | **Closed** |
| Preview graphic, OBJD word 75 (`0x457569`), dialog and thumbnail | **Closed** |
| Balloon picture keeps graphic 0 (`0x51035b`, `0x51068b`) | Already Ported (now verified) |
| Wrap to graphic 0 at or past the count (`0x438954`) | **Closed** |
| Signed draw-group interval, preview path (`0x45764f`, `0x45768a`) | **Closed** |
| DGRP view direction bitmask, preview path (`0x407847`) | Already Ported |
| Legacy DGRP direction byte sign-extended (`0x40794e`) | **Closed** |
| `SPR#` before `SPR2`, preview path (`0x4c8e0d`) | **Closed** |
| Shadow flag: measured floor diamond (`0x457574`, `0x43898b..0x4389e7`) | **Closed** |
| Shadow flag: the shadow tile drawn into the diamond (`0x4389ec..0x438a76`) | Deferred |
| Measured-union centring and the ≥3 margin auto-fit (`0x438660..0x438702`) | Already Ported |
| Dialog object picture, 120×120 on navy (`0x436408..0x436533`) | **Closed** |
| Dialog person portrait, 45×45 (`0x4363e8`, `0x4e9753`) | Already Ported |
| Second-cell flag of a rendered thumbnail (`0x438509`) | Deferred (unverified) |

## The preview fitter (`0x4384c8`)

`0x4384c8(definition, graphic, width, height, zoom, rect, mode)` fits one
object into a `width` by `height` surface. Its callers pass these graphics:

- **The dialog picture** passes the definition's preview graphic
  (`0x457569`: OBJD word 75, byte `0x96`, signed). The path is `0x4e52e4`,
  then `0x4e5306`, then `0x4e533a`.
- **The rendered catalog thumbnail** also passes the preview graphic
  (`0x4e58c4`, in `0x4e57a6`).
- **The headline** also passes the preview graphic (`0x4e5e58`). That
  caller is in `sims-render` and is not checked here.
- **A help balloon** calls `0x4e5306` directly (`0x51068b`). It passes its
  picture record's `+0x34`, which `0x51035b` sets to 0 through
  `0x51023e`. So a balloon always draws graphic 0, as before this change.

The balloon and the dialog therefore keep separate caches
(`Thumbnails::read_balloon` and `Thumbnails::read_dialog_preview`).

### Facing (Closed)

`0x4385b7..0x4385c9` takes the definition's default direction (byte
`0x7a`), adds 4, and keeps the `idiv` remainder by 8. The remainder takes
the dividend's sign, so -5 faces -1.

- **View.** `0x407847` matches the view whose direction has bit
  `1 << (facing & 31)`, so facing -1 needs bit 31. A version 20000 to
  20002 group stores its view's direction as a byte, and its loader
  sign-extends it (`0x40794e`). So that byte's bit 7 also sets bit 31.
- **Tiles.** The multi-tile rotation (`0x438c0b..0x438c49`) switches on
  `facing & 7`. Odd values put every tile at `(0, 0)`.

Before this change, the code took the Euclidean remainder (7), so it
matched bit 7.

### Graphic, wrap and interval (Closed)

`0x43878f` draws one tile with the graphic passed in. A multi-tile lead
passes its own graphic, unwrapped, to each tile (`0x438905`).

1. **Wrap.** A graphic at or past the tile's count (OBJD word 4,
   sign-extended) becomes 0 (`0x438954..0x43895d`).
2. **Pick.** `0x45764f` picks from the groups that `0x45768a` lists. Those
   are the IDs from word 3 to word 3 plus word 4 less one, in 16-bit signed
   arithmetic. A negative graphic, or one past the list's end, draws
   nothing.

Unlike the lot's draw (`0x43790d`), the preview does not refuse a first
group of 0. Before this change, the code always drew the first group (word
3), and skipped any tile whose count was not positive.

### Sprites (Closed)

A DGRP entry's sprite comes through `0x407a73 → 0x4c8deb → 0x4c8e0d`. That
looks up the ID's `SPR#` first, then its `SPR2`. An `SPR#` that is present
but does not decode draws nothing. Before this change, the code tried the
`SPR2` first.

`0x438b39..0x438b4c` offsets the frame's own rectangle to the sprite's
place. An `SPR#` frame's rectangle keeps its stored signed left edge, so
the sprite moves right by it; an `SPR2`'s left is 0. The bottom is placed
at the sprite's `y` less the rise, whatever the frame's stored top.

A picture is none once its sprites decode more than 4 Mi pixels together,
or once it has more than 4,096 sprites. Both guard against malformed files
that repeat a frame. No shipped object comes near either limit.

### Shadow flag (measurement Closed, tile Deferred)

The mode struct's byte +4 is the shadow flag. Only the rendered thumbnail
sets it (`0x4e589b`). Its value is `0x457574`: bit 0 of the master
definition's byte `0x98`, clear.

For each tile drawn with a view, the flag works like this
(`0x43898b..0x4389e7`):

- **Which tiles.** The tile's shadow code (`0x4573e7`) must not be -1. That
  is the case when its OBJD word 57 (byte `0x72`) is not -1.
- **Measurement (Closed).** The measured rectangle is unioned (`0x422665`)
  with the floor diamond, from `(x - (8 << zoom), y - (4 << zoom))` to
  `(x + (8 << zoom), y + (4 << zoom))` around the tile. This changes the
  zoom the fitter picks and where it centres the object, so it is ported.
  The diamond stays transparent.
- **The tile drawn (Deferred).** `0x4389ec..0x438a76` maps the code through
  table `0x6efcbc` by facing / 2. It then draws a floor shadow mask into the
  diamond through the lighting's tables (`0x492b67`, `0x4a142c`,
  `0x4a3bc3`, `0x438cf8`). The masks and the lighting are in
  `crates/sims-render` (see
  [the floor shadows decision](20261115-objects-cast-originals-soft-shadows-floor-under.md)),
  which this pass does not touch.

The balloon and dialog callers pass no mode, so they never measure or draw
the shadow.

### Fitting (Already Ported)

With no forced zoom, the fitter tries zoom 3, then 2, then 1. It measures
each one (`0x43878f` with A9 = 1). It accepts the first where
`(width - w) / 2` and `(height - h) / 2` are both at least 3, and falls back
to zoom 1. The object is drawn at `(width - w) / 2 - left`, with halves
rounding toward zero (`0x438660..0x438702`).

`Thumbnails::balloon_picture` and `rendered` already did this over the
picture's bounds. Those bounds now include the shadow diamond.

## The dialog's picture (`0x436279`)

For icon mode 0 (`(operand 7 >> 1) & 7`), the definition is one of two
things:

- the one that a `$Object` or `$Neighbor` token named;
- otherwise, the stack object's master (`0x45728d`).

Then:

- **A person** (`0x4575d2`) shows `0x4e9753`'s portrait, with rectangle
  `(0, 0, 45, 45)` (`0x4363e8`). This was already ported.
- **Anything else** (`0x436408..0x436533`), Closed:
  - With no catalog item (definition +`0x84` null), there is no picture.
    A tile of a multi-tile object other than its lead keeps none, so a
    `$Object` token naming such a tile (`0x44c1af`) shows nothing; the stack
    object's fallback is already its master.
  - Otherwise the picture surface (+`0x54`) is created and sized 125 by 127
    (`0x4364b6`). Its z-buffer is filled with `0xffff`. Its pixels are
    filled with global `0x6f2aa4`, RGB `(0, 0, 0x52)`, which is 565 colour
    `0x000a`.
  - `0x4cbb8d` targets `(0, 0, 120, 120)`, and `0x4e52e4` draws the object
    through `0x4384c8` with width and height 120, no forced zoom and no
    mode. So the object is auto-fitted, without its shadow.
  - The icon rectangle is `(0, 0, 120, 120)`.

`Thumbnails::dialog_picture` builds that picture, and `resolve_guid_icon`
uses it. Before this change, an object showed the 45×45 catalog icon.

The named icon `guid N` (`0x4366d8`) keeps the 45×45 catalog picture, and
mode 2 keeps the neighbour's portrait. The dialog layout already sizes an
icon that is not 45×45 by its own dimensions.

## Tests

These synthetic unit tests in `crates/sims-ui/src/thumbnail.rs` need no
private files. Each was checked to fail when its rule is reverted.

- `a_preview_faces_the_truncated_remainder_of_its_direction_plus_four`:
  - -5 faces -1 and matches bit 31, not bit 7;
  - 3 faces 7.
- `a_preview_draws_its_preview_graphic_wrapping_one_at_or_past_the_count`:
  - word 75 picks the group;
  - 2 of 2 wraps to 0;
  - -1 draws nothing;
  - the signed interval wraps past `0x7fff` to none;
  - base group 0 is drawn.
- `a_preview_takes_a_sprites_spr_hash_before_its_spr2`:
  - the 2×2 `SPR#` wins over the 1×1 `SPR2`;
  - a broken `SPR#` draws nothing;
  - an `SPR#` frame's stored left edge of 8 places it right of an `SPR2`
    at the origin.
- `a_preview_decoding_too_many_sprites_or_sprite_pixels_is_none`: both
  limits, each against a picture that fits.
- `a_legacy_draw_groups_direction_byte_is_sign_extended`: at facing -1,
  a version 20002 byte `0x80` matches, while `0x7f` and a version 20003
  `0x80` do not.
- `a_rendered_thumbnails_shadow_flag_measures_each_shadowed_tiles_floor_diamond`:
  - the flag bit;
  - the 32×16 and 64×32 diamonds;
  - a shadow word of -1 adds nothing;
  - the rendered cell moves the sprite's pixel by one row, and bit 0 of
    byte `0x98` set moves it back.
- `a_dialogs_object_picture_is_120_square_on_navy_where_the_icon_is_45`:
  - 120×120 on `(0, 0, 0x52)`;
  - auto-fit picks zoom 2 over zoom 3 (whose margin is 1);
  - the picture is centred;
  - the 45×45 icon is unchanged;
  - the balloon's graphic-0 pictures are not used;
  - no item gives no picture.

With `SIMS_INSTALL` set, the integration test
`ordinary_dialogs_format_tokens_resolve_icon_modes_and_caller_title_fallback`
also checks that icon mode 0 over a non-person stack object is 120×120,
navy in its corner, with the object drawn on it.

## Residuals

- **The shadow tile.** It is not drawn in the rendered thumbnail (see
  above). Only rendered thumbnails are affected, for objects with no kept
  `BMP_` and the flag on. No capture shows one.
- **A picture with only a diamond.** If no tile has a sprite, the picture
  is none, even with the flag on. The original would measure the diamond,
  draw the shadow tile alone, and keep that as the thumbnail.
- **Second-cell flag.** `0x4e57a6` sets mode 1 for the thumbnail's second
  cell. `0x438509` stores it at draw context +`0x35`. What the context does
  with it is not read, so it is still taken as changing nothing but the
  background.
- **Colour depth.** The dialog picture is composited in 8 bits a channel.
  The original draws on a 565 surface. Only the fill is 565-exact.
- **Person fallback.** A person whose portrait cannot be found still falls
  back to the object picture. The original always calls `0x4e9753` for a
  person.
- **Headline caller.** The headline caller (`0x4e5e58`) is in `sims-render`
  and is not checked here.
- **An empty near view.** Suppose a zoom draws no tile at all, for example
  because it has no view. `0x43878f` then returns its inverted empty
  rectangle. The subtraction at `0x4386bb` wraps to a width of 1, so the
  fitter accepts that zoom and draws nothing. Here an empty zoom is skipped,
  and a farther zoom is shown. Shipped objects have views at every zoom.
