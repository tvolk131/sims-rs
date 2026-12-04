# Portrait atlas cells in the phone book and family bin, the destination picker's keys, and the `sims-ui` residuals survey

- **Status:** Accepted
- **Date:** 2026-12-04
- **Scope:** `crates/sims-ui/` (`phonebook.rs`, `family_bin.rs`, their
  integration tests) and this record. `sims-game` is not touched. Every
  `sims-ui` change is additive, so `sims-game` builds without edits and
  draws exactly as before until it opts in.
- **Follows:**
  - #775 (`20261204-sims-ui-portrait-atlas-cell-and-font-line-count.md`):
    the atlas cell (`Faces::portrait`, `household::portrait_cell`);
  - #787 (Wave 15, §3 of its record): the boundary "`sims-game` passes
    the atlas cell; `sims-ui` blits it 1:1";
  - Wave 12 (`20261204-sims-game-wave12-zoom-global-space-dialog-thumb-resample.md`,
    §3): the destination picker's two open items.

## 1. The phone book's portrait (`cWinPhoneBook`, ctor `0x5221d0`)

### What 1.91 does

The dialog keeps one portrait atlas, a smart pointer at `+0x134`:

- **At `Init`** (`0x523275`, called at `0x5225b4`), it resets the slot
  (`0x5a5f79(0)`), takes the caller's type (`0x4256f4` → `0x5ed65e` →
  `0x4e9753`), asks `0x4e92a8(type, &atlas)` for the caller's atlas and
  stores it (`0x5a5f4d`).
- **On message `0x15`** (`0x522ae0`), when the families list's selection
  is unchanged (`0x522b1e`), it copies the members list's selection to
  `+0x13c` and calls `0x5231d7` (`0x522b59`). That function:
  - returns early only when the families list (`+0x110`) is empty
    (`0x5231e6..0x5231f3`: `0x5f5429` reads its item count, `+0xd8`), so
    Init's caller portrait stays only while the caller knows no one;
  - otherwise resets the slot (`0x5231ff`), maps the selected member to a
    neighbor (`0x523136`) and stores that neighbor's atlas. With no
    member selected, or a failed lookup, the slot stays empty.
- **The draw** (`0x522a5b..0x522ab7`): when the slot is set (`0x462070`),
  the window surface's `+0x9c` blits the source rect `(0, 0, 45, 45)` to
  `(left + 10, top + 10, left + 55, top + 55)` (left `+0x7c`, top
  `+0x80`), keyed. This runs after the phone icon's blit
  (`0x5229c0..0x522a55`), so the portrait lies over the icon's corner.

The source rect is the atlas's top-left cell: template 4600's cell 0 with
the face in it, the same cell #775 gave the dialogs.

### The port (additive)

- `phonebook::PORTRAIT_CELL` (45), `PORTRAIT_OFFSET` (`[10, 10]`) and
  `is_portrait_cell`: an image is drawn as an atlas cell only when it is
  45×45.
- `PhoneBookDialog::set_caller_portrait` / `caller_portrait`: the
  caller's cell. It is a private field, so the struct's API is unchanged.
- `PhoneBookDialog::shown_portrait(snapshot)`: the caller's portrait when
  there are no entries; otherwise the selected entry's, and none with no
  selection or an entry with no portrait, as the reset before the lookup
  does.
- `draw` blits `shown_portrait` 1:1 at `PORTRAIT_OFFSET` after the phone
  icon, in the native layout only. The compact layout (below 620×356) is
  the port's own and its first cards start above `+55`, where they would
  cover the cell.
- A card's 45×45 well draws a 45×45 cell at its own size, keyed, over the
  well's backing. The cards are the port's own two-column design, not
  1.91's two list boxes, so this only stops a cell being shrunk; it is not
  a 1.91 position.

**Unchanged today.** `sims-game` passes `Faces::face`, a 35×41 cut. It
is not a cell, so nothing is drawn at `(+10, +10)` and the wells keep the
fitted drawing. A test compares the frame with and without such a face
set as the caller's.

**Kept difference.** 1.91 updates the slot on message `0x15`, not at
once, so for a moment after `Init` its caller portrait can show over a
populated list. The port shows the state that message settles on.

### The `sims-game` hook (Wave 16)

In `game/special_panels.rs`, where the snapshot is built:

1. Set each `PhoneBookEntry::portrait` to `faces.portrait(art, guid, 0)`
   instead of `hud.face(guid)`.
2. When the dialog opens, call
   `phone_book.set_caller_portrait(faces.portrait(art, caller_guid, 0))`.

Both are drop-in: the field's type is unchanged.

## 2. The family bin's member buttons

### What 1.91 does

Each member of a family card is a button (vtable `0x66f5b8`), made at
`0x542c90..0x542cd1` with the rect `(0, 0, 45, [esi+0x1e0])`, and given
the hand cursor on hover (`0x542cbc`: `0x5e4b80(1)` sets `+0x16e`; the
cursor is `0x1a` at `0x5e4bb4`). Its picture is set at
`0x543599..0x543602`:

- `0x4e92a8(type, &atlas)` gets the member's atlas (`0x5435ab`).
- `+0x19c(atlas, columns, 3)` hands the atlas over as the button's state
  cells (`0x5e42b2`: `+0xd8` the bitmap, `+0xf0` the columns, `+0xec`
  the rows). The columns are 4 when the atlas's `+0x1c` is a multiple of
  4, else 6 (`0x5435be..0x5435d4`). The 180-wide atlas gives 4.
- The height is `[esi+0x1e0]` (`0x4ec0a0`) and the width 45 (`0x4ec07f`).
  `[esi+0x1e0]` is the row bitmap's height over 3 (`0x542c35..0x542c4a`),
  68 for the 690×204 row strip. So each button is 45×68 from the row's
  `(110, 14)` (`0x6f4fa8`), cut at the row's bottom.
- The bitmap offset is `(0, (68 - 45) / 2 - 5)` = `(0, 6)`
  (`0x542cd4..0x542ced`: `+0x144`, `+0x148`), which the blit applies
  (`0x5e4159`). So the cell is drawn at the row's `(110, 20)`.

A generic four-cell button picks its column in `0x5e3b40` (0 at rest,
1 pressed, 2 hovered, 3 disabled). The members' button class overrides
that slot with `0x543287`: cell 2 while pressed (`+0xe0`) or hovered
(`+0x169`), else cell 0, and never another row. A press does not outlast
the hover: captured motion off the button calls its leave
(`0x5e46a2`, slot `+0x10c`), and a plain button's leave (`0x5e475c`)
clears the press (`0x5e480a(0)`). So a member's button shows cell 2
exactly while the pointer is on it, and cell 0 otherwise.

### The port (additive)

- `family_bin::PORTRAIT_CELL` (45) and the `member_cell` constants
  `NORMAL` (0) and `HOVERED` (2).
- One private function, `member_buttons`, gives both the draw and the
  hit test the members' buttons: natively 45×68 from the row's
  `(110, 14)`, 48 apart, cut at the row's bottom.
- `FamilyBin::hover` records the member under the pointer;
  `hovered_member()` returns it as (family index, member index).
  `clear_pointer` and any scroll clear it, since the rows then hold
  other families, and `sync` drops it when its family or member is gone.
- `FamilyBin::member_cell(family, member)` returns `HOVERED` for the
  member under the pointer, and `NORMAL` otherwise.
- A 45×45 portrait in a native row is drawn as the button's whole
  picture: 1:1, keyed, 6 below the button's top, with no backing fill or
  outline. Any other size keeps the port's framed, scaled box at the
  row's `(110, 16)`, so today's frames are unchanged. That box is the
  port's calibration against captures, not 1.91's cell position.

### The `sims-game` hook (Wave 16)

In `neighborhood/mod.rs` (`FamilyMemberPortrait` at `:1861`):

1. Build each member's portrait as
   `faces.portrait(art, guid, bin.member_cell(family_index, member_index))`
   instead of `faces.face(guid)`.
2. Rebuild the row when `hovered_member()` changes, and show the hand
   cursor while it is `Some`.
3. What a click on a member does in 1.91 was not read here.

## 3. The destination picker's two open items

The picker (`DestinationMapPicker`) lives in
`crates/sims-game/src/destination_picker.rs`. `sims-ui` has no picker
code to change, so both items are recorded as `sims-game` follow-ups.

### Escape and Enter

The map screens' key handlers:

| Screen | Handler | Notes |
| --- | --- | --- |
| Downtown | `0x54c985` | Escape tests mode `+0x19c` |
| Studio Town | `0x566cb4` | Escape tests mode `+0x424` |
| Vacation | `0x56b934` | Escape tests mode `+0x1a4` |
| Old Town, Magic Town | `0x5dd823` (base) | no key code of their own |

In each, a busy flag first returns 0. Escape (`0x1b`) acts only in tool
modes 1 to 3. It calls the mode setter with 0 (Downtown `0x54c221(0)`),
which releases the tool's button (`0x5e480a(0)`) and resets the lots.
Keys `0x25..0x28` (the arrows) scroll (`0x54d589`). Every other key,
Enter (`0x0d`) included, goes to the base `0x5dd823`, which forwards it
to the focused child (`+0x40`).

None of this plays `UI_click`. The only sound on these paths is
`UI_Nhood_bdoze_cancel` (`0x6cda6c`, through `0x57a54c`) when a screen
leaves Bulldoze mode: Downtown at `0x54c27d`, Studio Town at `0x56659b`
and Vacation at `0x56b1fa`.

**Follow-up (`sims-game`).** The port plays `UI_click` when Escape or
Enter answers the picker. No traced path plays `UI_click`, so that sound
has no 1.91 source here. It is not yet safe to make both keys silent,
because three things were not read:

- which tool mode the VM's picker leaves the screen in (Escape from
  Bulldoze plays `UI_Nhood_bdoze_cancel`);
- what the focused child does with Enter (`0x5dd823` → `+0x40`);
- whether Escape answers the picker in 1.91 at all.

Until those are read, the follow-up is to drop `UI_click` from the two
keys, and to decide on any other sound once the mode and the child are
known.

### A lot the trip cannot visit

The lot-mode loops read here put every lot in mode 2 and disable none:

- `0x55b40a..0x55b42b`: every lot in the `+0x148` list;
- `0x55462c..0x55464a`: Old Town's 9 lots, with lots 3 to 8 also given
  the highlight `0x54f520(1)`.

Mode 2 gives mask 1 (`0x54f17c..0x54f188`), so a press on any lot plays
`UI_Nhood_click`.

Old Town's lot callback (`0x556305`) has two branches:

- lots 90 to 92 (`0x5a..0x5c`) go through `0x6f2a58`'s `+0x2c`;
- every other lot posts message `0x10` with the lot's id
  (`0x5dad37`).

It does not check whether the trip can visit the lot. So nothing found
here disables a lot, and the port's `UI_error` at the release has no
1.91 source in this code.

**Follow-up (`sims-game`).** Keep the press's `UI_Nhood_click` for every
lot. Whether the release's `UI_error` stays depends on what the VM does
with the answer (the Wave 12 path that errs when the VM refuses). This
was not traced past message `0x10`.

## 4. The survey of `sims-ui`-only residuals (#766, #768, #770, #775, #778)

| From | Item | Outcome |
| --- | --- | --- |
| #775 | the atlas cell outside the dialogs | **Closed** here for the phone book and family bin (§1, §2) |
| #775 | a strip narrower than 3 pixels | Kept: no installed instance |
| #766 | the tall Live strip (4918) and its subpanels, language `0x13`'s job nudges | Kept: one piece of work that moves every Live subpanel |
| #768 | the Build grid's right limit, the roof page, the catalog popup, the help wrap, the locale offsets | Kept: each needs a capture before a change |
| #768 | HUD details (interest cells and title, job icon, rank hit height, meter divider, the 224 extension) | Kept: each moves pixels in ratcheted HUD scenes and needs a capture |
| #768 | the family picker's portrait origin | Read: `0x6f4fa8` is `(110, 14)`, the button's origin; its cell is drawn 6 lower (§2). The port's framed box stays at `(110, 16)` for today's faces; an atlas cell goes to `(110, 20)` |
| #770 | sound items | `sims-game`'s; none is in `sims-ui` |
| #778 | none open | — |

## Verification

- New tests in `crates/sims-ui/tests/integration/`:
  - `phonebook::the_shown_atlas_cell_is_blitted_keyed_at_10_10`: the
    selected entry's cell 1:1 from `(+10, +10)` with its keyed corner
    transparent; the caller's cell on an empty list; none with neighbors
    but no selection; nothing in the compact layout;
  - `phonebook::a_neighbor_without_a_cell_shows_no_portrait_and_a_face_cut_draws_as_before`:
    no stand-in for a missing portrait; a 35×41 face leaves the frame
    unchanged;
  - `phonebook::a_card_well_draws_an_atlas_cell_at_its_own_size`;
  - `family_bin::a_hovered_member_shows_its_hover_cell_and_cells_draw_one_to_one`:
    hover over the 68-high button, the 3-pixel gap, `clear_pointer`, a
    press dragged off showing cell 0, and the 1:1 keyed draw 6 below the
    button's top of two members 48 apart;
  - `family_bin::scrolling_drops_the_member_hover`: a scroll, and `sync`
    with the family gone.
- The existing family bin oracle (`ui_ratchet::family_bin_chrome_matches_191_oracle`)
  and the layout and overlap tests pass unchanged.
- `Saved::FORMAT`, `PROTOCOL_VERSION`, `ALBUM_FORMAT` and `ratchet.txt`
  are untouched.
