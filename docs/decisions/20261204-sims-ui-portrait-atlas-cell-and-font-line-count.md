# The portrait atlas cell in dialogs, the stretched face, and the font's line count

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/household/{faces.rs, tests.rs}` and
    `crates/sims-ui/src/household.rs`
  - `crates/sims-ui/src/dialog.rs` and
    `crates/sims-ui/src/dialog/{icons.rs, layout.rs, load.rs}`, with
    `dialog/tests/{format.rs, presentation.rs}`
  - `crates/sims-ui/src/font.rs`
  - `crates/sims-ui/tests/integration/dialog.rs`
  - this ADR
- **Closes:**
  - the two `sims-ui` follow-ups of #769
    ([ADR](20261204-legacy-sims-content-resampler-portrait-and-rescan-audit.md)
    §2): stretch the face in `Faces::portrait`, and show the atlas's first
    cell as a person's dialog icon;
  - items 7 and 8 of #772's §4
    ([ADR](20261204-legacy-sims-app-tutorial-kit-package-and-rescan-audit.md)):
    the font's line count `0x60b793`, and the stale comment at
    `dialog/load.rs` (icon mode 3).

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` 12 and `ALBUM_FORMAT` 2.
Nothing outside `crates/sims-ui` changes, and `sims-game` compiles
unchanged. The ratchet's 28 scenes are byte-identical, and
`crates/sims-game/tests/ratchet.txt` is unchanged.

All addresses are Complete Collection 1.91, read from
`cache/harness-runtime/sims-image-00400000.bin` (base 0x400000). This is
disassembly only, with no new live capture.

## 1. The face in the portrait atlas (`0x4e7082`)

### What 1.91 does

#769's ADR §2 describes the atlas. These are the parts this change
depends on, re-read here:

- **The atlas.** It is 180×135 (`4 * [0x6f2650]` by `3 * [0x6f2654]`,
  `0x4e70d2..0x4e70e6`). The template is blitted with its own rect three
  times down (`0x4e716d..0x4e7196`).
- **The source rect.** It is `(l, t, l + (r - l) / 3, b)`, the strip's
  first third at the strip's own size (`0x4e719f..0x4e71c7`). It is
  reloaded at the top of each row, so every cell takes the first third.
- **The destination rect.** It is `(5 + 45c, 2 + 45r, 40 + 45c, 43 + 45r)`.
  This is the globals `0x6f2658..0x6f2664` (5, 2, 35, 41), advanced by 45
  across (`0x4e7214`) and 45 down (`0x4e71ea`).
- **The blit.** It is the bitmap's vtable `+0x9c` = `0x5dee3e`, then
  the DirectDraw wrapper's slot `+0x1c` (`0x60505f`, vtable `0x673ce8`),
  which hands both rects to `IDirectDrawSurface::Blt`. A source rect of
  another size is stretched to the destination rect.
- **The key.** `0x4e711e` gives the atlas the interface's key colour
  (`[0x6f2ab4]`, magenta), and its readers blit it keyed (the dialog's at
  `0x52477c`). So a magenta pixel is transparent wherever it came from,
  the face included.

### The port

- `Faces::face` is unchanged: the strip's first third cut to at most
  35×41 from its top left. The family bin, phone book and popups in
  `sims-game` keep reading exactly what they read before.
- `Faces` also keeps the whole first third (`household::first_face`)
  where it is larger than that cut (`Faces::insert_third`). The atlas
  reads it through the crate-private `Faces::atlas_face`, which is the
  same image as `Faces::face` for any third that fits. `Faces::insert`
  replaces both.
- `Faces::portrait` draws the face through `household::portrait_cell`.
  That stretches the third over the 35×41 rect at (5, 2) with the
  nearest-neighbour rule `floor(i * source / target)` on each axis.
  - DirectDraw leaves the filter to the driver. This is the rule the
    port's other stretched `Blt`s use (`sims-render`
    `neighborhood/frame.rs` `blit_keyed_subrect_stretched`).
  - For the sizes that matter (24→35, 37→41 and the exact fits), a
    16.16 fixed-point step (`(source << 16) / target`, the usual software
    stretch) picks the same source pixels. This was checked for every
    target pixel.
- An exact fit is copied pixel for pixel, as before. The face's pixels,
  alpha included, are copied over the template's.
- The cell is always 45×45, as the atlas's cells and their readers' rects
  are. Cell `c` holds the whole template's pixels from (`45c`, 0), since
  the atlas takes the template at its own size; before, `Art::cell` cut
  the template into four equal columns, which differs for a template
  that is not 180 wide. Where a smaller template leaves the cell
  uncovered, it is transparent. The face rect is drawn whole.
- The finished cell is keyed with magenta (`art::KEY`), face and template
  alike. The template is keyed already when `Art` loads it, so only a
  face's magenta changes, and no installed face has any.

### Correction to #769: no installed person is stretched

#769 counted 162 `BMP_` 2002 strips of 74×37 in the install. That count
is right, but none of them is a person's:

- The 162 sit in files whose `OBJD`s are objects (type 4, 128 files),
  doors and windows (type 8, 22 files), or types 12 (6 files), 10 (2), 7
  (1), 4 with 34 (2) and 4 with 7 (1).
- The portrait table holds person types only (`0x4e9753`, `OBJD` type 2).
  So `0x4e92a8`/`0x4e9260` never asks these strips for a face.
- Every person's strip in the install is 105×41, a third of exactly
  35×41: 422 in all, 174 loose in `*/Characters/` and 248 in the
  expansion archives. None has a magenta (255, 0, 255) pixel; two of the
  archived ones are 8-bit, the rest 24-bit.

So the stretch changes no installed portrait. It applies only to a
custom character with another strip size. The install test
`every_installed_persons_face_fits_its_portrait_rect_exactly` pins this:

- every person type's face (over 150) is 35×41;
- its portrait is the template's cell with the face copied pixel for
  pixel.

## 2. A person's dialog icon (`0x4363d1..0x4363e8`)

### What 1.91 does

- `0x4363d1` calls `0x4e92a8(entry, &bitmap)`. On success, `0x4363e3`
  stores that bitmap as the dialog's icon, and `0x4363e8..0x4363f7` sets
  the icon's source rect to `(0, 0, 45, 45)`. So the icon is the atlas's
  top-left cell: template 4600's first cell with the face in it.
  (`0x4363e8` is reached on failure too, with no bitmap stored.)
- `0x4e92a8` returns the entry's slot 1 (`+0x14`), building it when it is
  absent:
  - `0x4e9338` loads `BMP_` 2002 (`0x4e9260(entry, 0x7d2)`), and
    `0x4e934c` stores it as slot 0.
  - With the template loaded (`[0x6f26a8]`, `0x4e9359`), `0x4e936f`
    composites the atlas and `0x4e937e` stores it as slot 1.
  - **Without the template**, nothing is stored in slot 1, and
    `0x4e93b8` returns false. There is no icon.
  - **With no strip**, `0x4e938c` renders the head (`0x4e8c5d`, not
    ported, as before).
- The layout (`0x524a6c`, `0x524aaa`) tests the icon's source rect for
  45×45 and then reserves the portrait backing's size: `SimStub` 4992,
  through its `+0x1c` and `+0x20`.
- The draw (`0x524660..0x524782`) draws the backing, then the cell
  centered on it: `(stub - 45) / 2`, halved toward zero
  (`cdq; sub; sar`).

### The port

- **The atlas cell.** `dialog/icons.rs` `resolve_person_portrait` now
  returns `portrait_cell(template cell 0, face)`. It no longer scales the
  whole face to 45×45 (`normalize_face_45`, removed), which had no
  template and matched no 1.91 pixel.
- **Where the face comes from.** It is the same in both paths:
  - the interface's face (`Faces`);
  - else the type file's `BMP_` 2002, its first third. The old
    type-file path keyed the strip; the cell is now keyed as a whole
    (§1), as 1.91's atlas is. No person strip in the install has a
    magenta pixel, so this changes no installed icon.
- **The template.** It comes from `art`, so `resolve_guid_icon` takes
  `art: Option<&Art>` (`DialogContext::art`). An `art` without 4600 gives
  no portrait, as `0x4e9360` does.
  - `dialog::RESOURCES` gains 4600, so art loaded for dialogs alone has
    it.
  - The HUD's art (`hud::RESOURCES`) and the clean-room art already
    include it.
- **Backing and centering.** `dialog/layout.rs` and `dialog/draw.rs`
  already reserve and draw the backing for a 45×45 icon and center the
  cell with `/ 2` on `i32`. That matches `0x524a6c..0x524ae7` and
  `0x524660..0x524782`, and is unchanged.

**Pixels.** A person's dialog icon now shows the template's border
around the face, copied 1:1, where it showed the face scaled to 45×45.
No ratcheted scene shows a person's dialog icon: the 28 scenes are
byte-identical.

## 3. The font's line count (`0x60b793`) in the text box (`0x535266`)

### What 1.91 does

**`0x60b793`** is the font's vtable slot `+0x64` (pointer `0x6771e4`).
It takes `(text, length, width)`:

- **A width of exactly 0 returns 1** (`0x60b7a5..0x60b7b6`), whatever the
  text, even none.
- **Otherwise** it counts lines while it is short of `text + length`
  (`0x60b7b8..0x60b7d6`). Each line is `fit(p, length - used, width)`
  (slot `+0x60` = `0x60b620`). The count does not stop at a zero byte.
- **`fit` returns** 0 for a length of 0 or less (`0x60b643..0x60b64c`),
  and at least 1 otherwise (`0x60b77c..0x60b782`). A negative width is
  counted like any other: each word becomes its own line.

**`0x535266`** lays out the dialog's text box:

- The width is `[+0x84] - [+0x7c]`. At 0 or less, nothing is laid out.
- The lines the icon's band holds are `[+0xd8] / line height`, stored in
  `[+0xf0]`.
- The width beside the icon is `width - [+0xd4]`, stored in `[+0xe8]`.
- At `0x5352e0` it calls the line count with the text's whole length and
  the width beside the icon. Then:
  - **The count is at most the lines held** (`0x5352e9..0x53531c`). All
    the text goes beside the icon: `[+0xf0]` becomes the count, `[+0xec]`
    the whole length, and nothing goes under. The box is the band's
    height.
  - **Otherwise** (`0x535321..0x5353d7`), the lines held go beside, each
    fitted with the `strlen` of the rest (`0x535342`). The rest goes
    under at the full width (`0x53538f..0x5353b9`). The box is the band
    plus a line for each row under it.
- The draw (`0x534fe5`) draws the text beside the icon with `0x60b4a1`,
  in a box as wide as the width beside the icon and `[+0xf0]` lines high
  (`0x53507b`). `0x60b4a1` stops at the box's bottom (`0x60b510`).

### The gap and the port

The port decided "all beside" by splitting the text at the width beside
the icon and counting the lines. That is the same count, except at a
width of exactly 0:

- 1.91 counts 1. If the band holds a line, the whole text goes beside
  the icon in a box one line high, so only its first fitted line is
  drawn. At width 0, `fit`'s whole-word path (`0x60b714`) makes that the
  first word with its trailing spaces. Nothing goes under, and the box
  keeps the band's height.
- The port spread the text one word to a line and put the rest under the
  band.

`Font::line_count` ports `0x60b793`, and `text_box` now decides with it.
The lines beside are that count of fitted lines.

This case is reachable but rare. The width beside the icon is the text's
width minus the icon's width and 18.

- **With a title**, the least text width is the title's width plus the
  icon's width plus 18. So the width beside the icon is at least the
  title's width, and is 0 only for a title with no width.
- **Without a title**, the width search can land on exactly the icon's
  width plus 18.

### Deliberately not ported: a hang

In the "otherwise" branch, 1.91 fits each line with the `strlen` of the
rest (`0x535342`, `0x53539d`) and loops until the text's end. A zero byte
inside the text makes `fit` return 0 there, and the loop never advances.
The port always advances at least one character. The draw's own stop at a
line that starts with a zero byte (`0x60b525..0x60b535`) is already
ported.

## 4. The stale comment

`dialog/load.rs` said icon mode 3 loads `BMP_` `1000 + operands[1]`. It
now says `5000 + operands[1]` (`ICONS`, `0x4362ca..0x4362ef`), matching
the code beside it.

## Not ported (edge cases with no installed instance)

- **A strip narrower than 3 pixels.** Its first third is empty. 1.91
  still stores the atlas, since `0x4e936f`'s result is not tested before
  `0x4e937e`. That atlas holds the template alone, because the face blit
  fails. The port has no face, so it has no portrait. No installed strip
  is that narrow.

## Verification

- `python3 scripts/check_repository.py --history HEAD` = 0
- `cargo fmt --all -- --check`
- `cargo clippy --release --workspace --all-targets -- -D warnings`
- Three rustdoc `-D warnings` builds, all with `--document-private-items`:
  - `--workspace`
  - `-p sims-game --no-default-features`
  - `-p sims-game --no-default-features --features sound`
- `cargo test --release -p sims-ui`, with every `SIMS_*` unset and with
  `SIMS_INSTALL` and `SIMS_BINARY` set. The install test
  `every_installed_persons_face_fits_its_portrait_rect_exactly` ran.
- `SIMS_RATCHET=… cargo test --release -p sims-game --test ratchet` with
  `SIMS_INSTALL`: 28 scenes `ok`, byte-identical, with `ratchet.txt`
  unchanged.
- New unit tests:
  - `portrait_cell`: exact fit, 3×2 and 24×37 stretches, a fixed 45×45
    cell for smaller and larger templates, cell `c` reading the template
    from (`45c`, 0), keying of face and template.
  - `Faces::portrait` per cell; an oversized third cut for `Faces::face`
    and stretched whole for the atlas.
  - `Font::line_count`: width 0, no text, negative width, a zero byte.
  - `text_box` at a width of 0 beside the icon.
  - A person's dialog icon: the template's cell 0, the face at (5, 2),
    and none without the template. The type-file fallback reads a 6×4
    24-bit strip whose thirds differ; every pixel of the face rect is
    checked against the decoded first third, stretched.
