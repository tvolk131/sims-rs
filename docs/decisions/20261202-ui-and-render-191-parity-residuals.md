# sims-ui and sims-render 1.91 parity residuals: thumbnails, choice dialog, HUD text colours, depth and placement notes

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-ui/` (`thumbnail.rs`, `shop.rs`,
  `dialog/message.rs`, `balloon/draw.rs`,
  `hud/{panels,relationships,draw,layout}.rs`, tests) and
  `crates/sims-render/` (`assets.rs`, `assets/{preview,headlines}.rs`, and
  doc-only changes to `depth.rs`, `scene.rs`, `scene/placement.rs`,
  `lot.rs`, `censor.rs`, `grass.rs`).
- **Amends:** the markers these files still left **Unverified** after
  `20261202-formats-and-render-191-residuals.md` (#692) and
  `20261202-ui-and-render-191-preview-and-shadow-residuals.md` (#684).

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. The screenshot
ratchet's 28 scenes are unchanged, `ratchet.txt` included. No source file
in either crate says "unverified" any more: each marker is Fixed, Verified
(addresses in the doc) or Kept (addresses and the reason).

## Summary

| Item | Where | Address | Verdict |
| --- | --- | --- | --- |
| Thumbnail `SPR#` byte order, versions, global palette | `thumbnail.rs` `preview_sprite` | 0x4c8e0d, 0x41d3a7, 0x4c158b..0x4c15d5, 0x4c8d71, 0x438ad6 | Fixed |
| Interaction count at +4 of 0x457cb0's table | `thumbnail.rs` | 0x4569a3, 0x4755a7, 0x475a24, 0x475cc0, 0x475e0b..0x475e12 | Verified |
| Thumbnail shrink (0x4ba778 filter) | `thumbnail.rs` `rendered` | 0x4e57a6, 0x4e5a9f, 0x4e5aee, 0x636b98, 0x4cc0eb | Fixed (shares #692's resampler) |
| Thumbnail auto zoom with an empty near view | `thumbnail.rs` | 0x4387a1, 0x4e5ab1, 0x462070 | Fixed (no thumbnail) |
| Missing dialog string | `dialog/message.rs` | 0x6c29bc, 0x436a37, 0x4369de | Verified |
| Choice dialog layout | `shop.rs` `choice_layout` | 0x4417c6..0x441aed, 0x5093e9..0x5097c4 | Fixed; title measure Kept |
| Personality labels | `hud/panels.rs` | 0x520b18, 0x5213c5, 0x60b7e2, 0x4ff509..0x4ff538 | Fixed (box measure); colour Verified |
| Zodiac name | `hud/panels.rs` | 0x519dd7..0x519e65, 0x5e3ed0..0x5e3ee5 | Verified |
| House labels | `hud/panels.rs` | 0x52e03f..0x52e04d | Verified |
| Relationship numbers' colour | `hud/relationships.rs`, `hud/draw.rs` | 0x5284a2..0x5284ca, 0x528911..0x528939, 0x528230 | Fixed |
| Relationship bars lit | `hud/relationships.rs` | 0x52859e..0x5285b8, 0x52866a..0x528680 | Verified |
| Relationship icons' height | `hud/relationships.rs` | 0x5289d2..0x5289df, 0x528a24 | Verified |
| Lifetime number box top | `hud/relationships.rs` | 0x528951..0x528959 (int3) | Kept |
| `Depth::floor` | `depth.rs` | 0x4c811f, 0x4c82ef..0x4c833e, 0x4c9e38 | Verified |
| `Depth::point` | `depth.rs` | 0x49b8c4, 0x49b56d, 0x5ce2ae | Verified on level 1; upstairs Kept |
| `Depth::unproject` | `depth.rs` | 0x4a97c3, 0x4a98b3..0x4a9900 | Verified on level 1; level 2 Kept (sims-game) |
| `OBJECT_COLUMN` at every zoom | `scene.rs` | 0x4af414, 0x437b1f..0x437b3c, 0x4ac1c5..0x4ac2d1 | Verified |
| `sprite_rise` vs the lot view | `scene/placement.rs` | 0x438b12..0x438b20, 0x4b9991, 0x4b9a28..0x4b9a38 | Verified |
| `split_floors` halves | `lot.rs` | 0x53b98f, 0x467690, 0x4af4e7..0x4b0000 | Verified |
| Censor depth without people | `censor.rs` | 0x4b34fd, 0x5d3ac6, 0x5d3517, 0x4ac301 | Kept |
| Grass jitter's corner | `grass.rs` | 0x4a4791..0x4a47a0, 0x4791a6 | Verified |

## Decision 1: catalogue thumbnails read `SPR#` as the sprite cache does (Fixed)

#692 moved `sims-render` onto `LegacySpriteSet::load(data, resource_flags)`
and `GlobalCLUT.pal`. The catalogue thumbnail's own `SPR#` path still used
the old reader. `preview_sprite` now loads with the chunk's resource flags
(bit `0x10` set: little-endian, 0x41d3a7), passes version 999 over (its
rect is empty, 0x4c8d71, and the preview skips it, 0x438ad6), and takes
`GlobalCLUT.pal` (read once per install, `read_global_palette`, now public)
when the set has no palette word or a negative one (0x4c158b..0x4c15d5).
Without the global palette such a set draws nothing.

## Decision 2: the interaction count (Verified)

0x457cb0 returns the cached table object 0x4569a3 builds (constructor
0x4755a7, load 0x475a24). The load reads the table's first word
(0x475cc0, 0x475cd7..0x475cea) and stores it sign-extended at +4
(0x475e0b..0x475e12), so +4 is the interaction count the thumbnail tests.

## Decision 3: the thumbnail shrinks through the speech picture's filter (Fixed)

The thumbnail draw 0x4e57a6 calls 0x4384c8 at 0x4e58c4 (result ignored) and
then the same 0x4e5aee the speech picture uses, at 0x4e5a9f, with cell 37.
That is #692's two-pass cubic resize (0x4ba778 → 0x4ba79c) over 5-6-5
words (the port's display; 0x4ba806..0x4ba840 picks a 5-5-5 path, packer
0x4bb448, on a 5-5-5 display), the output side the ceiling of the source times the scale (0x636b98
under control word 0x1b3f, 0x6da974). `sims-render` now exports
`shrink_into_cell`, used by both the speech picture and the thumbnail; the
port's box filter (`area_sample`) and its own `fit` are gone. The two cells
are put side by side (0x4cc0eb: twice the first cell's width, its height),
opaque, in 5-6-5 widened to 8 bits.

Auto zoom: a zoom whose view draws nothing keeps the empty rectangle
(0x4387a1 starts it at 0x7fffffff / 0x80000000), which "fits"; 0x4e5aee
then returns null and 0x462070 drops both cells. So an object whose near
view is empty has no thumbnail, as in 1.91; a view that is too large still
steps down a zoom.

## Decision 4: the choice dialog (Fixed; measure Kept)

`choice_layout` follows 0x4417c6..0x441908 and 0x4419b9..0x441aed: a
300×400 window centred, the title bar 9 down and 20 high, the 200×300 view
centred between 38 below the top and 51 above the bottom, the 18×34 arrows
9 outside it, and OK and Cancel (100×33) 9 above the bottom, a third of
the spare 100 apart (0x5093e9..0x509502, 0x509507..0x5097c4).

**Kept:** the title's height is the measured text plus 5 (0x50923e) and
the window widens for a long title (0x509320..0x5093dc,
0x536e5d..0x536ea0); the layout has no fonts, so neither is modelled. The
pet dialog is 300×300 with its own layout (0x441c0f..0x441d29, 0x521911).

## Decision 5: HUD text colours (Fixed and Verified; hover Kept)

The shared button class's 4-state colour table (0x4ff4d6..0x4ff538) is:
normal 0xc679 (the port's `LABEL`), pressed cyan, hovered white, disabled.
0x5e3b40 picks the state.

- The personality labels (0x520b18, 4 states at 0x520f8b..0x520f91), the
  zodiac name (0x519dd7..0x519e65) and the house labels (0x52e03f..0x52e04d)
  draw normal. The personality labels are right aligned (align 2,
  0x5213c5) in a box the widest label's measure plus 3 wide, and the
  measure is the font's box measure (0x60b7e2), so the port now uses
  `Font::box_width` there (Fixed). Their hovered white and pressed cyan
  are Kept: the HUD's pointer does not reach those panels' drawing.
- The relationship entry is a 4-state push button (0x5281ef..0x5281f5) that
  stays pressed while its balloon is open (0x528230). Its numbers take the
  table's colour (0x5284a2..0x5284ca, 0x528911..0x528939): cyan while
  open, white while only hovered, else `LABEL` (Fixed). `Kind::Relation`
  keeps its one `lit` flag (sims-game sets it); the draw works out "open"
  from the balloon: lit, and the relationship balloon shows this entry's
  person, by guid (`RelationHelp`'s relation before `hud::fit`, the new
  `Balloon::relation` after it, which `fit` sets and every other balloon
  leaves `None`), as the original ties the balloon to
  the entry (0x51c09c..0x51c0c0), so a resize that moves slots does not
  press the hovered card. The bars are bright while the entry is
  enabled and hovered or pressed (0x52859e..0x5285b8, 0x52866a..0x528680),
  which `lit` already is; 0x528598 only picks the blend routine.

## Decision 6: render notes (Verified, two Kept)

The doc comments now carry the addresses in the table. Two notes stay
Kept:

- `Depth::point` above level 1: 1.91 offsets the person's model
  (0x5922d2..0x592394), about −993 a floor, where the port's level adds the
  lot's −967. Its only caller, sims-people's person depth, uses level 1.
- `draw_censor`: 1.91 re-locks the depth surface after the people pass
  (0x4b34fd; [0x6f0c20] from [surface+0x5c], 0x4b0232..0x4b0243), and the
  mesh renderer turns depth writes on for opaque materials (render state
  0xe, 0x5d3ac6, 0x5d3517). Whether the people's depth reaches what
  0x4ac301 reads needs a native read of [0x6f0c20] there; the port keeps
  people out of the censor's depth.

## Tests

All install-free and synthetic:

- `thumbnail.rs`: `a_previews_spr_hash_is_read_as_the_sprite_cache_reads_it`
  (flag `0x10`, big-endian 505, a negative palette word, version 500, no
  global palette, 999), `a_rendered_thumbnail_shrinks_through_the_speech_pictures_filter`
  (60 → 38, a 10×10 picture at 37×37),
  `a_rendered_thumbnail_is_twice_its_cells_width_and_opaque` (a 60×60
  two-colour sprite through `rendered`: 76×38, its edges and the blend),
  `a_rendered_thumbnail_keeps_a_near_zoom_that_draws_nothing_and_has_none`;
  the older thumbnail tests give their fixtures far views that draw.
- `tests/integration/shop.rs`: the choice dialog's window, view, arrows,
  buttons and title row.
- `hud/tests/subpanels.rs`:
  `a_relationship_entrys_numbers_take_the_four_state_text_colours` and
  `a_drawn_relationship_entry_is_pressed_while_its_balloon_is_open`.
- `sims-render` `assets/tests.rs`: `a_shrink_refuses_coordinates_past_32_bits`.

## Residuals

- The pet choice dialog's 300×300 layout (0x441c0f..0x441d29).
- The choice dialog's title measure (+5, 0x50923e) and widening.
- Hovered/pressed colours of the personality, zodiac and house labels
  (0x5e3b40).
- The lifetime number box's top, hidden by int3 at 0x528951..0x528959.
- Picking on level 2 (sims-game `pick.rs`: 0x4b07b3, 0x4a990a, 0x4a99b1).
- The censor's depth with people in it ([0x6f0c20] at 0x4ac301).
- A split tile whose floor is 255 with no diagonal: the port splits it,
  1.91 draws it whole (0x4aff8d).
- `Depth::point` above level 1 (0x5922d2..0x592394).
- The personality labels 3 pixels higher in language 0x13
  (0x5213aa..0x5213b9).
