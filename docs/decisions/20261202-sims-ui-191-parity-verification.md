# sims-ui 1.91 parity verification

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/{font.rs, house.rs}`
  - `crates/sims-ui/src/dialog/{layout.rs, tests/presentation.rs}`
  - `crates/sims-ui/src/hud/{live_strip.rs, controls.rs, work.rs, tests/strip.rs}`

This pass checks the claims that `crates/sims-ui/src/` marked
**unverified** for the font, the house value, the message dialog's layout,
the live panel's portraits, the panel's selection follow and the job
title. They are checked against the Complete Collection 1.91 code, at
`cache/harness-runtime/sims-image-00400000.bin` (base 0x400000). Each item
ends in one of three states:

- **Verified:** the code is read and the port matches it. The doc comment
  now gives the addresses.
- **Fixed:** the port did not match. The port now matches, with a synthetic
  test.
- **Kept:** the port knowingly differs, or the claim is still open. The
  reason is given.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
`crates/sims-game/tests/ratchet.txt` is unchanged, and the ratchet's 28
scenes still pass. The house panel (`panel-house`) shows
the architecture value the lot stores, not one counted by
`house::architecture`.

## Summary

| Item | Address | Status |
| --- | --- | --- |
| Font range 0x60b898 | `0x60b080`, `0x60b083`, `0x60b4d7`, `0x60b510` | **Fixed**: a line starting with NUL ends the wrapped text |
| Line draw at NUL | `0x60b20a`, `0x60b308` | **Fixed**: the line ends at NUL |
| Fitting and absent glyphs | `0x60b620`, `0x60bef1` | **Verified** |
| Job title past its box | `0x52fe74`, `0x60b510`, `0x60b5ab`, `0x60b2c1` | **Verified** |
| Dialog icon band origin | `0x524006..0x52408b`, `0x523705`, `0x5e9b53` | **Fixed** |
| Dialog line left over beside a short icon | `0x5351cc`, `0x5350ad`, `0x5350b8..0x5350de` | **Fixed** |
| Dialog text at NUL | `0x4369de`, `0x436a3d`, `0x53507b`, `0x535176`, `0x60b510` | **Fixed** |
| Dialog bigger than the window | `0x523fe3`, `0x524582`, `0x5dc247`, `0x5ddb0c` | **Kept**: the port's guard |
| Anchored dialog | `0x523b43..0x523b59`, `0x436d36`, `0x523d3e`, `0x523b5f` | **Kept**: the anchor is the host's |
| Live panel portraits | `0x5189ca..0x518a70`, `0x518ca6`, `0x4ebdfa`, `0x6f3a60..0x6f3a68` | **Verified**: 4 by 2, at most 8 |
| Portrait slots for members without a Sim | `0x51cf55` | **Kept**: the snapshot compacts |
| Panel follows the selection | `0x4cf9a4`, `0x4cf9c4`, `0x445501`, `0x445449`, `0x4513f7` | **Kept**: host side |
| Wall side without its neighbour's wall | `0x4795c5`, `0x4796df..0x479797`, `0x47b006` | **Fixed**, first value **Kept** |
| Curve text that is not well formed | `0x461423`, `0x6c4670` | **Kept**: in `sims-sim` |

## Fixed

**Font range and NUL (`font.rs`).**
- 0x60b898 takes a byte c when `[font+0x24] < c < [font+0x24] +
  [font+0x28]`, unsigned. The constructor sets the two fields to 0 and
  0x100 (0x60b080, 0x60b083). Nothing else in the font code, its loader
  (0x60b97f) or its creator (0x607f3a..0x6080ac) writes them, and they are
  not read from the `.ffn`. So the only byte outside the range is 0.
- The wrapped draw 0x60b4a1 returns at once when the text is empty or its
  first byte is out of range (0x60b4d7). Its loop (0x60b510) also stops
  when the next line starts with an out-of-range byte. That line and every
  later one are dropped.
- `Font::break_lines` now stops at a line that starts with NUL.
- Fitting (0x60b620) runs to the text's length and never asks the range,
  so a NUL inside a line is fitted like any byte. Only its whole-word scan
  (0x60b714..0x60b74e) stops at NUL, which the port already did.
- The line draw 0x60b20a ends at a NUL (0x60b308). `Font::draw_line` now
  does the same.
- Tests: `lines_break_as_the_original_fits_them` (new NUL cases),
  `a_lines_draw_ends_at_a_zero_byte`.

**Dialog icon band (`dialog/layout.rs`).**
- The band is the number of lines that sit beside the icon. The original
  measures it from where the text is first put, before the final pass
  cuts the title.
- The title gadget is made by 0x523642. It is sized to its text with a
  margin of 2 all round (0x523705; margins from 0x5e9b53), so it is the
  title's line and 4 more. The text is first put 18 under that box
  (0x524006..0x524041).
- The icon's reach is `icon_h + inset_y + 27 - first_top`
  (0x524048..0x52408b), then rounded to whole lines (0x5351cc).
- The port measured from the final text top (without the +4) and used the
  horizontal inset in place of the vertical one. Both are fixed.
- The final pass then cuts the title to its line (0x52434a) and puts the
  text 18 under it (0x5243dd). That part already matched.
- Tests: `the_icons_band_rounds_to_whole_lines` now uses an icon 11 high,
  which gives the same two lines as before. It adds a 7-high icon, which
  now puts no line beside it, and a frame whose insets differ (20 across,
  12 down), which moves the lines across only.

**Dialog line left over beside a short icon (`dialog/layout.rs`).**
- The band is the icon's reach rounded to whole lines (0x5351cc). A reach
  that rounds below zero, for an icon a line or more shorter than the
  title's box plus 4, gives a negative band.
- One line left over fits beside the icon when the font's measure of it
  is no wider than the room there (0x5350ad). That measure is 0x60b7e2:
  the advances up to a zero byte, plus the font's `width_extra`. The port
  compared the bare advances, so a line exactly as wide as the room went
  beside the icon where the original puts it under.
- The original draws that line at the text's top plus the band's lines
  times the line's height (0x5350b8..0x5350de). With a negative band that
  is above the text's top. The port drew it at the text's top.
- Tests: `a_line_left_over_beside_a_short_icon_goes_up_by_the_band`,
  `the_line_left_over_fits_beside_the_icon_by_the_fonts_measure`.

**Dialog text at NUL (`dialog/load.rs`, `dialog/layout.rs`).**
- The Sim dialog fetches each of its strings through 0x4369de, which copies
  it with `strlen` (0x436a3d). A resource string therefore ends at its
  first NUL, and one that is then empty takes the default
  (0x436a26..0x436a37). `Message::from_file` now does the same, so such a
  dialog is sized without the text after the NUL.
- A message made another way can still hold a NUL. The lines beside the
  icon are one wrapped draw (0x53507b). The lines under it, or the one
  line left over, are another (0x535176). Each stops at a line that
  starts with NUL (0x60b510), while the dialog keeps the size fitting
  measured. The port now drops each region's lines from the first one
  that starts with NUL.
- Tests: `a_dialogs_strings_end_at_a_zero_byte`,
  `a_dialogs_text_ends_at_a_line_that_starts_with_a_zero_byte`.

**Live panel portraits (`hud/live_strip.rs`), verified.**
- The panel makes 8 portrait buttons (0x5189ca..0x518a70) and lays them
  out once (0x518ca6 → 0x4ebdfa). They start at (9, 55) of the panel
  (0x6f3a60, 0x6f3a64), which is (9, 5) of the port's strip. They are 45
  apart and wrap when the next would pass 189 (0x6f3a68).
- That is always 4 columns and 2 rows. The 1024 layout (0x51f258..0x51f260)
  moves only the subpanel.
- Member n of the family takes button n, for the first 8 only
  (0x51cf14..0x51cf1f). There is no scrolling.
- The port computes the columns from the room before the gadget. That
  gives 4 at both of the original's window sizes, because the gadget
  stays at the same x in the wider layout. The 4 columns and 8 portraits
  are now explicit caps.
- A window narrower than 800, which the original does not have, still
  gets as many columns as fit before the gadget, down to one. From 661
  wide the portraits stay clear of the gadget; below that the one column
  overlaps it.
- Test: `a_large_family_wraps_before_the_gadget` adds a 1024 by 768 case
  and a 760 by 600 case.

**Wall side without its neighbour's wall (`house.rs`).**
- The wall service 0x4795c5 builds a record on its own stack. Its east and
  south style words (+0xc, +0xe) are written only when the east or south
  neighbour owns the wall (0x479755..0x479797, 0x4796df..0x479721). The
  constructor 0x53b96e never writes them.
- 0x47b006 reads those words for every segment bit, with no skip. Its loop
  calls the service from the same stack frame for each tile, and nothing
  between two calls reaches those slots.
- So a side whose neighbour lacks the wall reads the last style the service
  wrote in this count. The order is level 1 then 2, rows then columns,
  skipping tiles with flag 0x20, with east and south carried apart.
- The port costed such a side as 0. It now carries the last written word.
- 0x4797e2 keeps a lot's cells mirrored, so a consistent lot never reads
  the carried word. A tile on the last row or column, or a save whose
  mirror is broken, does.
- Test: `a_side_whose_neighbour_lacks_the_wall_reads_the_last_style_written`.
  It pins rows before columns, the skip of a flag-0x20 tile, east and
  south carried apart, and the carry into level 2.

## Verified

**Job title past its box (`hud/work.rs`).**
- The title's table entry is 95 by 45 (0x6f4210, 0x6f4214). Its text box
  (0x52fe74) is 95 wide and runs from the icon cell's height down to 45
  under the gadget's top: 23 high for a 22-high cell. The text is left
  aligned.
- The wrapped draw draws each line whose top is above the box's bottom
  (0x60b510), whole. It passes no clip of its own to the line draw
  (0x60b5ab), which then clips only to the surface (0x60b2c1).
- The port already did this. Only the doc changes, and it moves onto
  `draw_work`, which it describes.

## Kept

**Dialog bigger than the window.**
- The original sizes a dialog without looking at the window. The width
  search doubles with no cap (0x5240f1), and the size is set once at the
  end (0x524582..0x5245a0).
- A plain message dialog (mode 0) is centred by 0x5dc247, and 0x5ddb0c
  stores the rect with no clamp. An oversized one overhangs each side it
  overflows by half the excess, and a modal one's buttons can be off
  screen. The anchored modes do not clamp either.
- The port keeps its guard, which narrows the dialog and keeps a centred
  modal dialog's buttons on screen. An anchored one keeps to the window's
  right edge and can still lose its left side in a tiny window. This is a deliberate divergence: a dialog that the player
  cannot dismiss is worse than a different shape. A dialog that fits is
  placed as the original places it.

**Anchored dialog.**
- The placement dispatch (0x523b43..0x523b59) sends mode 1 to 0x523d3e and
  mode 2 to 0x523b5f. The Sim dialog with an anchor passes mode 1
  (0x436d36).
- Mode 1 picks the quarter of the window that the anchor overlaps most
  (0x523ddd..0x523e2a), then puts the dialog by the anchor's corner for
  that quarter (to 0x523ee2).
- Mode 2 centres, then, if the dialog grown by 5 on each side overlaps
  the anchor, moves it above or below the anchor, 5 away, or to 5 from the
  window's top or bottom.
- The port's layout is not given the anchor, so it keeps its own corner
  placement. Passing the anchor is host work.

**Portrait slots for members without a Sim.**
- The original caps the family roster at 8 before looking up portraits. A
  member whose portrait lookup fails leaves its slot hidden (0x51cf55);
  later members do not move up.
- The port's household snapshot lists only residents with a live object,
  so a member without one lets the ninth member into the strip. Keeping
  roster indices is snapshot work.

**Panel follows the selection (`hud/controls.rs`).**
- The panel follows a notification with flag 8. It reads a selection the
  notifier caches (`[notifier+0x1ec]`, 0x4cf9a4).
- These send it: clicking a Sim (0x4d4ddf) or a portrait (0x51bd7e), both
  through 0x4cf9c4, and the full refresh (0x4ce41b). Entering a lot
  refreshes (0x4f254a), except on the branch at 0x4f2510. Before that it
  selects the family's first Sim (0x4f2409) only when the lot has no
  selected Sim of the family (0x4f2400).
- These do not: the next Sim (0x445501, which is Space and the lot's own
  pick), letting go of the selection (0x445449), and the scripts' select
  (0x4513f7). After one of these the panel's state stays with the Sim
  before, while the needs, mood and job it draws follow the new one
  (0x4e986d).
- A mode change with flag 8 selects the cached Sim on the lot again
  (0x4ce689).
- The host calls `Controls::follow` before every layout, so the port follows
  every change. Matching would mean sending the notification only from the
  paths above, which is `sims-game` work.

**First value of the carried wall style.**
- The first value of a count is what the objects' value (0x444cb9, run just
  before at 0x4160aa) left in those stack slots. It depends on that code's
  last path, so it cannot be settled statically. It is taken as 0.
- A runtime check would break at 0x47b07b on the first tile and read
  `[ebp-0xb4]`.

**Curve text that is not well formed (`house.rs` doc).**
- The scanner 0x461423 copies each `(` to `)` and keeps the point when
  `sscanf("(%d;%d)")` (0x6c4670) reads both numbers.
- It keeps `(100;90 coins)` and out-of-range numbers as `sscanf` reads
  them, which `sims_sim::motives::Curve::parse` drops. It drops
  `(100 ;90)`, which the port keeps. It rounds the span to single
  precision before taking the reciprocal (24-bit precision from
  0x4eedf5), where the port uses the whole span.
- The parser belongs to `sims-sim`, outside this pass. The install's
  curves are well formed and narrow.

**Other markers left as they were.** These were not in this pass's list:
- `thumbnail.rs`: the table word +4 and 0x4ba778's filter
- `shop.rs`: the dialog's own size and its frame's border
- `dialog/message.rs`: the text selection
- `hud/panels.rs`: the labels' colours
- `hud/relationships.rs`: where the lifetime number's box starts
