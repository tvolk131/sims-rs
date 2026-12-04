# sims-ui: commercial Buy positions, a 1.91 coordinate-table audit, and geometry invariants

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:** `crates/sims-ui/` only. `sims-game` builds unchanged, and
  `ratchet.txt` is untouched: all 28 scenes pass.
- **Prompted by:** shifted root icons in Buy Mode on a commercial lot.
  `buy.rs` gave every commercial catalog the residential by-room table
  (`0x6f35d0`). That put the cash register's art at row 3, on the
  strip's bevel.

All addresses are Complete Collection 1.91, read from the image at base
`0x400000`. The UI's position tables are in zero-initialised data
(`0x6f0000` and up), which static initializers fill at start-up. An
image of the loaded process holds them; the file on disk does not.

## 1. Buy Mode: each catalog's own tables

`0x506765` switches on the catalog (`BuyZone::catalog`). Each case
reads its own root table and subcategory table, indexed by the `STR#
150` column:

| Catalog | Root table | Subcategory table |
|---|---|---|
| 0 by room | `0x6f35d0` | `0x6f3590` |
| 1 by function | `0x6f3550` | `0x6f3510` |
| 2 `Downtown` | `0x6f34d0` | `0x6f3390` |
| 3 `Vacation` | `0x6f3450` | `0x6f32d0` |
| 4 `Community` | `0x6f3410` | `0x6f3290` |
| 5 `StudioTown` | `0x6f3490` | `0x6f3350` |
| 6 `MagicTown` | `0x6f33d0` | `0x6f3310` |

- **The four commercial tables** (`0x6f34d0`, `0x6f3450`, `0x6f3410`,
  `0x6f33d0`) hold `[242,8] [284,12] [318,12] [369,14]`, then
  `[241,61] [285,59] [322,55]` (columns 4 to 6, which a commercial lot
  hides), then `[364,64]`.
- **`0x6f3490`** is the same except column 3, which is `[358,14]`.
- **The seven subcategory tables** are identical:
  `[251,10] [289,10] [327,10] [365,10] [251,58] [289,58] [327,58] [365,58]`.

`buy::ROOT_POSITIONS` and `buy::SUBCATEGORY_POSITIONS` are indexed by
catalog, with their addresses in `ROOT_POSITION_TABLES` and
`SUBCATEGORY_POSITION_TABLES`. The layout takes column `c`'s point from
its own catalog's table. The residential tables do not change, so no
ratcheted pixel moves.

## 2. The coordinate audit

### Method

- **Static tables.** Every `.bss` table that a static initializer
  fills with `[x, y]` pairs between `0x6f0000` and `0x6f6000` was
  collected. Each was matched against `sims-ui` constants by value and
  by cited address. The matches are now registered (section 3).
- **Computed positions.** These were read in the disassembly, routine
  by routine, across Buy, Build, Camera, Options, the HUD, the
  neighborhood screen and the family screens.
- **Position strings.** Some positions are neither static nor
  computed. They are `"(x;y)"` strings in `UIText.iff` (`STR# 140` to
  `147`, read with `sscanf("(%d;%d)")` at `0x5001cc`, format
  `0x6c4670`). These come from the install, are per language, and are
  cited where they are used.
- **How fixes were tested.** Each candidate fix was kept only if:
  - the disassembly settled it;
  - the 1.91 oracle tour (`sims-game --test ui_oracle_tour`) did not
    regress; and
  - the ratchet still passed.

### Fixed

| What | Before | After | Source |
|---|---|---|---|
| Buy commercial roots | the by-room table | each zone's table | section 1 |
| Build toothpick dividers | `(266, 2)`, `(535, 2)` | `(269, 6)`, `(539, 6)` | `0x500ec9..0x500f2b`: x `0x31` and `0x13f` past the panel at `0x6f3640` = 220, y 6 |
| Build page arrows' y | 32 | 26 | `0x500e2f`, `0x500e40`: `push 0x1a` |
| Build previous-page arrow's x | 539 | 546, or further left for an arrow wider than the 12 px before the grid; on the Roof tool, an arrow wider than its own gap takes the compact layout | `0x500e27`: `0x222` less the panel offset, the same convention as undo at `0x6f2c58` |
| Roof pitch buttons, wide layout | fitted to the strip, from y 6 with gaps of 3 | tops 6, 35, 55 and 76 when the measured buttons fit between them; otherwise the fitted stack as before | `STR# 147` `(10;1)`, `(10;30)`, `(10;50)`, `(10;71)`, read at `0x529192..0x5291cd` and placed at `0x529360`, plus the panel's 5 |
| Interests grid left edge | arrow width + 6 | arrow width + 4, in both the layout and the page size (so 912 px fits three columns) | `0x51f8fc..0x51f913` |
| Interests left arrow's x | 3 | 2 | `0x51f8a2`: `push 2` |
| Interests arrows' y | `(h - 49) / 2` | `top + (h - 49 - top) / 2` | `0x51f87d..0x51f8a1`, where `top` is the grid's top (`0x51f72b..0x51f742`) |

The oracle tour's Build strip scores, before → after. Each Build fix
raised the scores it touched, and none lowered any.

| Shot | Before | After |
|---|---|---|
| build-top | 0.9836 | 0.9893 |
| build-terrain | 0.9609 | 0.9667 |
| build-water | 0.9943 | 1.0000 |
| build-wall | 0.9678 | 0.9748 |
| build-wallpaper | 0.9842 | 0.9911 |
| build-plants | 0.9930 | 1.0000 |
| build-floor | 0.9635 | 0.9704 |
| build-roof | 0.9866 | 1.0000 |
| build-doors | 0.9919 | 0.9988 |
| build-windows | 0.9930 | 1.0000 |
| build-stairs | 0.9919 | 0.9976 |
| build-fireplace | 0.9943 | 1.0000 |

The Camera (0.9779), Options (0.9921) and Buy (1.0 and 0.9970) shots
did not change. The tour's floors live in `sims-game`, so they are left
as they were.

### Audited, not changed

These differ from the port, or may differ. Each needs a capture, or a
change outside this record's scope, before it is touched. This record
changes none of them.

**Build**

- **Grid right limit.** Native ends the catalog at `W - 4`; the port
  ends it at the next-page arrow. They differ at 792 px.
- **Roof pattern page.** Native holds 8 patterns only at width 800,
  and 16 otherwise (`STR# 147` `(256;20)`, `(460;20)`). The port sizes
  the page by the width available.
- **Catalog popup** (`0x5081af`, `0x50878e`, `0x508caf`). Native is
  559 wide, placed at `parent_right - 559`, at least 127 high. The port
  is `W - 240` wide at x 240, at least 80 high.

**Options**

- **Help text wrap** (`0x50fc63..0x510045`). Native wraps at 367 and
  530 with no body offset. The port uses 357 and 520 with +4.
- **Locale offsets.** Language `0x11` moves some rows by +4; language
  `0x13` moves rows by −6, −3 and +4 (`0x514535`, `0x51482f`,
  `0x514b7d`, `0x5152b1`). The port has none.

**HUD**

- **Interests cells.** The native stride is the cell widget's own width
  + 3 and height + 2 (`0x51e2d6..0x51e302`). The cell widget's size
  comes from the widget class, which was not traced here. The port
  keeps its 120 × 25 cells.
- **Interests title** is at `(5, 0)`, or `(10, 5)` (`0x6f3af0`,
  `0x6f3ae8`), plus the font's inset. The port keeps `(6, 2)`.
- **Smaller items:**
  - the inventory sort tabs, heading and slots (`0x51aa96..0x51ac9e`);
  - the job panel's requirement icon, 1 px off (`hud/work.rs`);
  - the rank counter's hit height, 13 against 15;
  - the empty need meter's divider;
  - the portrait slot index after a member that does not resolve;
  - the width extension of 224, which native applies only at 1024 px.

**Neighborhood and family screens**

Nearly all of these positions are calibrated against oracle shots, or
are structural. Their native sources are recorded here for later work:

- **Family editor:**
  - roster origin `(111, 121)`, stride `(120, 140)`, cells 85 × 105
    with the image at `(15, 10)` (`0x6f5060`);
  - name labels and fields (`0x6f5080`, `0x6f5028`);
  - bottom buttons centred at `(200, 600)` (`0x6f50b0`);
  - the personality heading (`0x6f4ff0`);
  - biography `(22, 425, 761, 96)` (`0x6f5010`).
- **Family picker:**
  - surname row y 0, or 4 in languages `0x0f`, `0x11`, `0x12` and
    `0x14` (`0x6f4fa0`);
  - portraits from `(110, 14)`, 48 apart (`0x6f4fa8`);
  - number columns (`0x6f4f70`, `0x6f4f80`).
- **Tables the port does not use:**
  - `0x6f4fe0` and `0x6f4f78`;
  - the travel filter strip `0x6f58a0..0x6f58d7`, which `travel.rs`
    ports by formula.

## 3. The native-table registry and its parity test

- **`sims_ui::native_tables::tables()`** lists the static tables the
  crate copies as whole arrays, as `(address, what, points)`. It is not
  every static position the original has: positions it stores one at a
  time (the HUD cluster) are checked through the laid-out HUD instead.
  The points come from the constants the crate uses. There are 48
  tables:
  - Camera frame sizes (`0x6f0ef0`);
  - the Build tool buttons (`0x6f2bf0`), redo and undo (`0x6f2c50`);
  - the Buy previous arrow (`0x6f3610`) and the dispose thumbnail
    (`0x6f3698`);
  - the 14 Buy tables;
  - the fame, house and pet panels (`0x6f3c38`..`0x6f4518`);
  - the 13 job-panel tables by language (`0x6f41f0`..`0x6f4420`);
  - the neighborhood bar (`0x6f58d8`, `0x6f5928`) and the family bin
    (`0x6f5c18`);
  - the four destination map bars (`0x6f53b0` Downtown, `0x6f5750`
    Magic Town, `0x6f5f58` Studio Town, `0x6f62a0` Vacation Island).
- **`tests/integration/native_tables.rs`** runs when `SIMS_BINARY`
  names the image (`cache/harness-runtime/sims-image-00400000.bin`),
  and does nothing without it.
  - It reads each registered table and asserts exact equality.
  - It lays out the HUD and checks 21 cluster positions against
    `0x6f4530..0x6f4550`, `0x6f45a0..0x6f4610`, the clock box
    (`0x6f4578`, `0x6f4580`) and the money box's right end (x from
    `0x6f4590`, y from `0x6f459c`, as `0x539077..0x53908e` reads them).
  - It lays out every Buy catalog's root and every category's
    subcategories and compares each button with the image's table for
    that catalog. The table addresses and the columns each zone shows
    are written out in the test, not taken from `sims-ui`, so a wrong
    zone-to-catalog mapping fails it too. The seven subcategory tables
    hold the same points, so for them only the points are proved.
  - Three cluster entries are stored but never read back as positions
    (`0x6f4558`, `0x6f4594`, `0x6f4618`), so they are not checked.
- **What catches the commercial bug.** A registered table only proves a
  copy is right, not that the layout reads it:
  - aliasing the commercial constants to the by-room table fails the
    registry comparison on all five commercial tables;
  - routing commercial layouts back to the by-room table, with every
    constant left right, passes the registry comparison. The Buy layout
    comparison above fails instead, as does the install-free
    `buy_buttons_take_their_catalogs_own_points` (section 4).

## 4. Geometry invariants

`tests/integration/geometry.rs` checks the following.

- **Exact per-catalog coverage (no install).** For every catalog —
  residential by room and by function, and the five commercial zones —
  at 800 × 600, 1024 × 768 and 1280 × 1024:
  - every root button stands at its catalog's own table point for its
    column;
  - every subcategory button of every category stands at its
    subcategory table point;
  - every root point is right of the cluster, inside the strip, and at
    least 30 px from its siblings.
- **Containment and separation (no install).** At each size, the sweep
  covers:
  - every HUD view, with a household selected so each live panel lays
    out its interior, and fitted to its art as the game fits it
    (`hud::fit`): each live panel, every Interests page, Buy, Build and
    each Options tab. The Interests cells must appear, with arrows both
    ways when they need more than one page;
  - every Buy catalog and category on every page (`total_pages`), with
    a 120-item catalog that pages them all;
  - every Build tool on every page, slots included, with 40 roof
    patterns so the Roof tool pages;
  - the Camera strip.

  Each interactive control must:
  - stay inside the screen, and inside its strip when it stands right
    of the cluster (all of Buy, Build and Camera);
  - share no pixels with a sibling. Without the strip's art only the
    Buy slots are checked: the Buy buttons fall back to 36 px squares
    the native points were not made for.

  Each paged layout must show the previous arrow on every page but the
  first and the next arrow on every page but the last.
- **Art larger than the original's (no install).** With the procedural
  art's 36 px buttons, the four roof pitch buttons stay apart. A 13 px
  previous-page arrow leaves the 12 Build tools where a 9 px one does.
  With a 13 or 20 px arrow, the Roof tool's second page still shows it,
  clear of its siblings.
- **Interests page size (no install).** At 800, 912 and 1024 px, page
  one holds 6, 9 and 9 cells, all left of the next-page arrow.
- **With the install's art** (`SIMS_INSTALL`):
  - the same sweep is run again with real sizes, the install's Buy
    catalog, and the Build catalog as the game loads it (built-in
    floors and wallpapers, plug-ins and the install's roof patterns). At
    least 20 Buy categories and 6 Build tools per size must page;
  - each strip control's opaque art, in the cell it draws at rest (1 for
    a selected button), measured as its strip draws it (Build fits
    subtool art into its cell), must stay inside the strip and off its
    bevel: at least 4 rows from its top and from its bottom;
  - no two siblings' opaque art may overlap;
  - restoring the old alias makes this report the commercial
    column-1 art at rows 3..38.

Overlaps and exceptions the original itself has are listed explicitly,
each with its source. Any other overlap fails, and so does one of these
that grows past the size given.

| Exception | Size | Source |
|---|---|---|
| Rotate right and rotate left against zoom in, and against zoom out | 10 × 5 each | 27 × 27 buttons at `0x6f45f8` `(9, 127)`, `0x6f45f0` `(43, 127)`, `0x6f45e8` `(26, 105)` and `0x6f45e0` `(26, 149)` |
| Options checkboxes, one row against the next | 20 × 1 | 21-high art stepped 20 by `STR# 145` `(200;20)` |
| The help boxes of the Options labels `OptionsHelp::InterfaceEffects` and `OptionsHelp::CharacterDetail` | up to 12 × 6 | left labels at `STR# 145` `(275;9)` stepped 20; right labels right-aligned to 480 (`0x514a77..0x514af0`); each box is as wide as its text |
| The Buy Back button, 2 px left of the strip | 2 px | `0x50706e`: `push -2`, centred down the panel |
| The by-function root column 2's art, on bevel row 2 | 2 rows | `0x6f3550` `(322, 1)` |
| Need controls, one row against the next | 100 × 1 | 100 × 20 controls 19 apart from `(0, 21)` (`0x519a34..0x519a9e`) |
| Job skill labels, one row against the next | 62 × 1 | 15 apart at `0x6f4420` and its language tables; the 16 px height is measured from the original's screen, not traced |
| Job gadgets against the skill labels | up to 5 × 16 | gadgets 95 wide (`0x6f4210`) from x 3 (`0x6f4270`) reach past the labels' x 93 (`0x6f4420`) |
| The fourth relationship list button's art, on bevel row 97 | 1 row | font 6's height + 1, then each 20 px button a pixel below the last (`0x51dd1d..0x51ddde`), so y 77 |

## 5. Housekeeping

- **`sims_ui::pie::SOUNDS`.** The doc comment said `sims-game` did not
  play the sounds. Since #765, `sims-game` plays them as `PIE_APPEAR`,
  `PIE_HIGHLIGHT` and `PIE_SELECT`. The comment now says so, and names
  each sound's call site:
  - appear at `0x5eba16`;
  - highlight at `0x5eb593`;
  - select at `0x5eb421`, which needs a highlighted entry.

  All three are gated by `+0x17c`.

## What would reopen this

- **A capture that disagrees.** If a live capture of a commercial lot's
  Buy strip, or of the Interests panel, disagrees with the tables
  above, the capture wins.
- **New overlaps or exceptions.** Any addition to the native overlap
  list or the bevel exceptions needs its own source address.
- **A deferred item.** Taking up an item from "Audited, not changed"
  needs the oracle tour and the ratchet run alongside it.
