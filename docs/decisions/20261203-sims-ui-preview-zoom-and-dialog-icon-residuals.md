# A person's dialog icon is its face or nothing; an empty preview zoom is taken

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:** `crates/sims-ui/` only:
  - `src/dialog/{icons.rs, load.rs}`
  - `src/thumbnail{.rs, /catalog.rs, /preview.rs}`
  - `src/buy/dispose.rs`
  - their unit tests
- **Closes:** two residuals of
  [`20261202-ui-preview-thumbnail-dialog-picture-parity.md`](20261202-ui-preview-thumbnail-dialog-picture-parity.md)
  (#674):
  - *Person fallback*;
  - *An empty near view*.
- **Amends:** that ADR's summary of the balloon and dialog fit. It also
  amends its account of icon mode 2, which now takes mode 0's path.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. The ratchet's 28
scenes are byte-identical and `crates/sims-game/tests/ratchet.txt` is
unchanged. The public signatures of `sims-game` and `sims-viewer` are
untouched. `sims-ui` changes its public API in two ways:

- `Thumbnails::insert_balloon` and `insert_dialog_preview` take
  `[Rendered; 3]`, and `thumbnail::Rendered` is now public. Nothing outside
  `sims-ui` calls those two functions.
- `Thumbnails::has_balloon_pictures` is new.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

| Item | Where | 1.91 | Result |
| --- | --- | --- | --- |
| A person whose portrait is absent | `dialog::icons::resolve_guid_icon` | `0x436399..0x436403`: person (`0x4575d2`) → table (`0x4e9753`) → face (`0x4e92a8`) or no icon | **Ported**: no object picture |
| Which types are persons, and which the table lists | `is_person_guid`, `in_portrait_table` | the definition's own type; every registered type-2 definition | **Ported** |
| Portrait source | `resolve_person_portrait` | `0x4e9260(entry, 0x7d2)`: `BMP_` 2002 only | **Ported**: 2001 and 2000 dropped |
| Icon mode 2 (neighbour) | `dialog::load` | `0x4362f4` → `0x43634a` → the same `0x436399` path | **Ported**: shares `resolve_guid_icon` |
| A forced zoom outside `1..=3` | `thumbnail::catalog::fitted` | `0x4385d5`: unchecked into the camera; `0x407847` finds no view | **Verified**: draws nothing (as before) |
| An empty zoom in the auto fit | `fitted`, `Rendered`, the sell popup | `0x4387a1` empty rect; `0x4386c1` wraps; `0x4386e6` accepts | **Ported**: taken, slot blank |
| `rel` icon with no mood strip | `NamedIcon::Relation` | `0x4e94a4`: `BMP_` 2003, else `0x4e8c5d` renders | **Boundary**: needs the people renderer |

## 1. A person's dialog icon (`0x436399..0x436533`)

Icon modes 0 and 2 meet at `0x43634d` with a type definition in
`[ebp+0xc]`. Mode 3's custom `BMP_` is handled first, at `0x436362`. Then:

1. **`0x43639e` checks for a person.** `0x4575d2` tests `OBJD` +0x12 for
   type 2. Anything else goes to the 120×120 object picture at `0x436408`.
2. **`0x4363a9..0x4363ba` looks up the table.** `0x4572af` reads the
   type's GUID. `0x4e9753` searches the interface's person table
   (`0x6f2698..0x6f269c`, entries of `0x44` bytes keyed by GUID) from
   start to end. On `-1` it jumps straight to `0x436536`. That is the
   named-icon step, which mode 0 and mode 2 never reach with a string, so
   **no icon**.
3. **`0x4363d1` reads the face.** `0x4e92a8(index, &bitmap)` is called. On
   success (`0x4363dc`) the bitmap becomes the icon at `+0x54`. On failure
   nothing is set. Either way the rectangle becomes 45×45 (`0x4363e8`), and
   the code goes on to `0x436536`. **A person never reaches `0x436408`.**

`0x4e92a8` itself works like this:

- It returns false for an index out of range.
- It redraws the entry through `0x4e8c5d(index, 1, 0)` when the entry's
  `+0x18` byte is set.
- It takes the entry's bitmap (`+0x14`, `0x409660`).
- If that is empty, it calls `0x4e9260(entry, 0x7d2, tmp)`. `0x4e893e`
  finds the definition (`0x43ac10`), and `0x5a5752` loads **`BMP_` 2002**
  from the type's file.
  - When that loads, the face is stored (`0x4e899e(entry, 0, …)`). If the
    sim stub `0x6f26a8` is loaded, it is composited (`0x4e7082`) and stored
    again (`0x4e899e(entry, 1, …)`).
  - When it does not load, `0x4e8c5d(index, 1, 1)` renders the face from
    the person's 3D head, and the entry's bitmap is taken.
- It returns whether the bitmap is non-empty.

The port now matches steps 1 to 3:

- **`resolve_guid_icon`.** For a person type it returns the portrait when
  `in_portrait_table` holds. Otherwise it returns None. It no longer falls
  through to `resolve_object_picture`.
  - **`is_person_guid`** classifies by the definition, as `0x4575d2` does:
    - a made character is a person;
    - otherwise the catalog's definition of the GUID decides by its kind;
    - only a type the catalog lacks falls back to a live person object.
  - **Neighbour records.** A neighbour record no longer counts as a person
    by itself. The neighbourhood also keeps records of other kinds, and for
    those mode 2 shows the object picture.
  - **`in_portrait_table`** models the table: a made character, or **any**
    registered definition of type 2. Startup lists every one, so a later
    definition of another kind with the same GUID does not remove the entry.
    This matches `sims_vm`'s `in_portrait_table`. `is_listed_person`, which
    `$NeighborLocal` uses (the winning definition's type, as `sims_vm`'s
    `listed_person_type`), is unchanged.
- **`resolve_person_portrait`.** It reads the interface's `Faces` first (the
  table entry's bitmap), then `BMP_` 2002. The old fallbacks to `BMP_` 2001
  and 2000 are gone, because 1.91 never reads those IDs.
- **Install check.** The Complete Collection install has 426 person
  definitions. 4 have no `BMP_` 2002, and none of those 4 has a 2001 or
  2000. Dropping the fallbacks therefore changes nothing on the install.
- **Icon mode 2.** It now calls `resolve_guid_icon` too. It reads the
  neighbour's type through `0x425afe` and `0x43634a`, then takes the same
  path from `0x436399`. A person neighbour therefore gets the table check,
  and a non-person record gets its object picture.

`a_persons_dialog_icon_is_its_portrait_or_none_never_a_picture` builds an
in-memory index and catalog with these types:

- a listed person with `BMP_` 2002;
- a person with only 2001 and 2000;
- a live person of a type the catalog lacks;
- a non-person object;
- a person definition shadowed by a later object definition with the same
  GUID.

Each type has a dialog picture ready.

- **Mode 0.** Only the object and the shadowed type show the picture
  (120×120). The table still lists the shadowed type. The listed person
  shows a 45×45 face, and the other two show nothing. A face in `Faces`
  takes priority over the file.
- **Mode 2.** The test then reads four dialogs through
  `Message::read_with_context`, one for each neighbour record:
  - unlisted: nothing;
  - object: 120×120;
  - listed: 45×45;
  - faceless: nothing.

## 2. The object preview's zoom (`0x4384c8`)

- **Forced zoom (`0x4385cf..0x438659`).** When the caller passes a
  pointer, `0x4385d5` reads the zoom and `0x4b4509` stores it at camera
  `+0x20` with **no range check**. The draw (`0x43878f`) then finds its
  view through `0x407847(direction, zoom)`. That routine walks the group's
  views for the first whose direction bits include the facing and whose
  zoom field **equals** the argument. A zoom of 0, 4 or more has no view in
  any group, so `0x438985` skips the tile and the rectangle stays empty:
  nothing is drawn. The port already returned None for a forced zoom
  outside `1..=3`. That stays, and is now documented and tested.
  - 1.91's only forced zoom is 2: the Hunger right slots, `0x6f3990` and
    `0x6f3994`, and `0x6f3910` and `0x6f3914` for pets.
- **Auto fit (`0x438660..0x438702`).** It tries zooms 3, 2 and 1. Each
  half-margin is `(rect.left - rect.right + side) / 2`, rounded toward zero
  (`0x4386bb..0x4386df`). The zoom is taken when both are at least 3
  (`0x4386e6`). A zoom that draws nothing keeps the rectangle `0x43878f`
  starts with at `0x4387a1`: left and top `0x7fffffff`, right and bottom
  `0x80000000`. Its `left - right` wraps to `-1`. The margins are then
  `(side - 1) / 2`, so any slot at least 7×7 **takes the empty zoom**, and
  `0x438702` draws nothing. The union leaves out any sprite rectangle with
  no area (`0x4643b2`), so a zoom whose sprites all have no area stays
  empty too.
  - The port used to skip an empty zoom and show a farther one. Now
    `object_pictures` keeps each zoom's `Rendered`:
    - `Picture`;
    - `Empty`: no view at that zoom, or no sprite drawn;
    - `Oversized`: past the port's budget.
  - `fitted` takes `Empty` at a width and height of 1, so the slot stays
    blank. `Oversized` never fits, as before: the original would measure a
    rectangle far wider than the slot.
  - The rendered catalog thumbnail (`thumbnail::cells`) already kept an
    empty zoom this way.
  - `dialog_picture` shows the navy fill alone when its nearest fitting
    zoom is empty.
  - The buy-mode sell popup (`buy::dispose`) draws the same fit. It used to
    fall back to the catalog icon whenever the fit gave no picture. It now
    does so only when no preview was read
    (`Thumbnails::has_balloon_pictures`), so an empty zoom leaves its
    preview blank. `object_pictures` therefore keeps the three measures
    even when no zoom draws, once the definition is read.
    `a_sell_popups_empty_preview_stays_blank_and_only_no_preview_falls_back`
    shows the catalog thumbnail without a preview, and nothing over three
    empty zooms.

Tests:

- **`a_forced_zoom_outside_one_to_three_draws_nothing`:** zooms 0, 4, 5 and
  `u32::MAX`.
- **`an_empty_zoom_fits_and_leaves_the_slot_blank`:**
  - an empty zoom 3 in 168×127;
  - an empty zoom in a 7×7 slot, taken, and in a 6-wide slot, not taken;
  - an empty middle zoom;
  - an `Oversized` zoom 3 stepping down to zoom 2;
  - the dialog fill.
- **`a_zoom_with_no_view_or_no_sprites_draws_nothing`:** a group with
  sprites at zooms 1 and 2 and an empty zoom-3 view renders `Empty` at 3,
  0 and 4.
- **`a_read_preview_keeps_an_empty_near_zoom_so_the_slot_stays_blank`:**
  the same group goes through the readers (`read_balloon`,
  `read_dialog_preview`) from an in-memory index. The balloon fit takes
  the empty zoom 3, a forced zoom 2 still draws, and the dialog picture is
  the fill alone.

The forced-zoom test and the `render_zoom` test pin behaviour the port
already had. The other new tests fail on the old code.

The ratchet's balloons and dialog pictures all draw at their fitted zoom,
so the 28 scenes are unchanged.

## 3. The `rel` named icon (`0x4e94a4`)

Icon mode 4's `rel` (`0x436762..0x436816`) looks up the first relation of
the selected Sim in the person table and passes that index to `0x4e94a4`,
which:

- takes the entry's second bitmap (`+0x1c`), first redrawing it through
  `0x4e8c5d(index, 8, 0)` when its dirty byte is set;
- if that is empty, loads **`BMP_` 2003** (`0x4e9260(entry, 0x7d3, …)`)
  and stores it as kind 2 (`0x4e899e(entry, 2, …)`);
- if no 2003 loads, calls **`0x4e8c5d(index, 8, 1)`**.

`0x4e8c5d` takes the person-table index and a mask of what to draw:

- **Common steps.** It finds the definition (`0x4e893e`), the person
  (`0x4e9608`, `0x4e9652`, a vtable `+0x20` call) and a surface
  (`0x5c1856`).
- **Flag 1 (the 45×45 face).** It draws the head through `0x4e725f`, then
  `0x4e9000`, and composites it through the portrait stub (`0x4e7082`).
- **Flag 8 (the five-face strip).** It draws the strip through `0x4e7448`
  (`0x4e8dab`) and stores it as kind 2 (`0x4e899e`). When the third
  argument is 1, a successful draw is also written back to the type's file
  as `BMP_` 2003 through `0x4e9000` (`0x4e8dd7`).

Both draw the person, which belongs to the people renderer in
`sims-people`, not to `sims-ui`.

The port's `NamedIcon::Relation` reads `Faces::moods` (the interface's
copy) or the type's `BMP_` 2003, and shows its third fifth. Without a
strip it shows nothing. 8 of the 426 install persons have no `BMP_` 2003.
Rendering their faces would need the people renderer to be passed into
`sims-ui` (or a host-supplied rendered strip in `Faces`). That would add a
crate dependency, which this pass does not do. **This stays the
boundary.** The same holds for a listed person with no `BMP_` 2002 (the 4
above), whose portrait 1.91 renders through `0x4e8c5d(index, 1, 1)`.

## Residuals

- **Rendered faces.** As covered in section 3, a person with no `BMP_`
  2002, or a `rel` subject with no `BMP_` 2003, gets no picture here.
  1.91 draws one from the 3D head through `0x4e8c5d`. A host can fill the
  gap by putting a rendered face into `Faces` (`insert`, `insert_moods`).
- **The sell popup's graphic.** `0x50cd37` draws the sell prompt's object
  through `0x4e52e4`, with the definition's preview graphic. `sims-game`
  (`hud/draw.rs`) fills only the balloon cache (graphic 0) for the prompt,
  so the popup fits graphic 0's zooms. This predates this pass. The fix is
  for `sims-game` to read the dialog preview for the prompt, and for
  `buy::dispose` to fit that. It is left to the `sims-game` owner.
- **The exact linked definition.** 1.91 tests the definition a neighbour
  record or object links to. The port looks the GUID up in the catalog and
  takes the winning definition. The two differ only when one GUID has
  definitions of different kinds.
- **A view with an odd zoom field.** `0x407847` matches any zoom value
  equal to the camera's. The port renders zooms 1 to 3 only, so a group
  whose view carries zoom 4 cannot be forced to it. 1.91 never forces a
  zoom other than 2.
- **A made character's own file.** `0x4e893e` reads the made character's
  own definition. When `Faces` lacks the face, the port reads the template's
  file, as before.
