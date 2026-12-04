# The Door and Window Tools keep doors and windows drawn, the pointer picks the terrain shown, and the Buy and portrait follow-ups are audited

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only.
- **Follows:**
  - [Buy subcategory availability and the cutaway Door/Window tool](20261204-sims-ui-buy-subcategory-availability-and-cutaway-door-window-tool.md)
    (#786). Its `sims-render` half, `Focus::door_or_window_tool`, waited
    on the host to set it. That was S2 of #784's legacy `sims-sim` rescan.
  - [The portrait atlas cell and the font's line count](20261204-sims-ui-portrait-atlas-cell-and-font-line-count.md)
    (#775).
  - [Wave 13](20261204-sims-game-wave13-ground-pick-hotkeys-dialog-edges.md)
    §1: the residual of a ground pick between a terrain edit and the next
    draw.
  - [Build classification and hover flags](20261203-sims-vm-build-classification-and-hover-flags.md)
    (#747): the door and window offsets `0x487241` and the Control drag
    `0x485a43`, items 14 and 15 of `docs/legacy-mining-audit.md`.

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` stays 12 and `ALBUM_FORMAT`
stays 2. The co-op wire is unchanged, and `ratchet.txt` is unchanged (28/28
scenes byte-identical).

All addresses are Complete Collection 1.91, read from
`cache/harness-runtime/sims-image-00400000.bin` (base 0x400000). This is
disassembly only, with no new live capture.

| Item | 1.91 | Result |
| --- | --- | --- |
| Door and Window Tools under walls down and cutaway | `0x4cea33`: Build Mode and tool 8 or 9 | **Wired** (§1) |
| Choosing either tool in the Roof view | `0x4cf10f..0x4cf120`: the radio goes to Walls Up | **Ported** (§1) |
| The lot cache across the tools | `0x4cf0e6..0x4cf10a` flushes it | Already covered: the cache keys on the flag (§1) |
| A Buy subcategory that is disabled | Chosen and lit like any other | Already matched; now tested (§2) |
| `sims-game`'s portraits and line counts against #775 | The atlas cell where 1.91 reads `0x4e92a8` | Two windows read the face instead; a `sims-ui` boundary (§3) |
| The ground pick after a terrain edit | The frame's own terrain | **Fixed** (§4) |
| Held door and window offsets `0x487241` | Reads four globals that are always 0 | Nothing to port (§5) |
| The door/window Control drag `0x485a43` | Hover mark, and a press that sells the wall object | Not ported; the `sims-vm` boundary is in §6 |

## 1. The Door and Window Tools keep doors and windows drawn (#786)

**The flag.** `Game::door_or_window_tool` is true in Build Mode with
`BuildTool::Doors` or `BuildTool::Windows`. Those are tools 8 and 9 in
`BuildTool` order, the button index `0x4cf12a` stores in the panel's
`+0x68`. `0x4cea33` returns 1 when the panel is in Build Mode (`+8` is 0)
and that tool is 8 or 9. `Game::draw_frame` sets
`focus.door_or_window_tool` from it beside `focus.tool`, before every
frame. A tool the HUD still notes outside Build Mode does not count.
`sims-render` then skips the walls-down and cutaway hide for a walled
object (`0x4aeaa8`, `0x4aa48d`).

**The other cameras.** These are the `Camera`/`Focus` sites in `sims-game`
outside `draw_frame`:

- The picture-in-picture (`special_effect.rs`) copies the house camera
  (`..self.view.camera`), flag included. It draws the lot as the house view
  does.
- The sound feed's projection (`sound/feed.rs`) copies the camera too. It
  only projects points and draws nothing.
- The neighborhood's custom-lot thumbnail (`neighborhood/mod.rs`) and the
  photo shot's resize (`camera.rs`, `Shot::resized`) build a camera with
  `Focus::default()`: no tool is in hand there, which matches.
- The ratchet runner sets `view.camera` and then draws through
  `draw_frame`, which sets the flag from the HUD.

**The lot cache.** 1.91's tool setter `0x4cf0c9` compares "the old tool is
8 or 9" with "the new tool is 8 or 9". When they differ in Build Mode, it
flushes the lot cache (`0x4cf0e6..0x4cf10a`, `0x4b0bd1`). `LotCache` keys
on `focus.door_or_window_tool` (`sims-render` `cache.rs`), so a frame is
never reused across the flag. That covers the tool change and also a mode
change, which changes the flag. Nothing else is needed.

**The Roof view.** The same setter, when the new tool is 8 or 9 and the
wall/roof radio (`+0x48`) is 8 (Roof), calls `0x4cef10(1, 1)`
(`0x4cf10f..0x4cf120`). That is the call the Walls Up button makes. So
choosing the Door or Window Tool in the Roof view leaves it for walls up.
`Game::select_build_tool` now does the same: `roof_view` clears and the
walls go up. Other tools keep the Roof view, and without the Roof view the
walls stay as they are. It is this player's view, so it applies in co-op
too.

**Tests** (`game/tests/door_window_tool.rs`):

- **The flag:** on for Doors and Windows, and off for Hand, Wall, Floor and
  Wallpaper. It is off in Live and Buy Modes, even with the Door Tool still
  noted.
- **The Roof view:**
  - Hand, Wall and Roof keep it.
  - Doors and Windows leave it for walls up, and the next frame's
    camera radio shows Walls Up lit and Roof out.
  - Without the Roof view, walls down stays.
- **With `SIMS_INSTALL`:** on the Goth house, take the objects that hide
  with the walls.
  - **Walls down:** Doors and Windows draw exactly the ones the walls up
    draw, through the lot cache. Wall and Hand draw what Live Mode draws.
    Buy and Live Modes, entered with the Door Tool chosen, hide them again.
  - **Cutaway**, with the pointer over the first door or window whose
    cut hides some of them: Doors and Windows draw them all, and Hand
    hides some again.

## 2. Buy subcategory selection under the availability matrices (#786)

**What 1.91 does.**

- **A category press** (`0x50648e` → `0x5064fb..0x5065b1`):
  - sets the inside-a-category flag (`0x4cf3c8(1)`);
  - sets the category with the catalog's setter (`0x4cf48c` and its
    twins). That setter zeroes the subcategory when the category changes;
  - always sets subcategory 0 (`0x4cf4c4(0)` and twins);
  - lights button 0 (`0x507086([+0x400])`). `0x507086` clears all 8
    buttons' highlight and lights the one passed while inside a category.
  - No step reads the availability matrices.
- **The layout** (`0x506765`) shows, labels and enables each button. It
  sets the enabled byte (`+0x168`) from the matrix. It never reads or writes
  the panel's subcategory (`+0xac`, `+0xb4`, …), so a choice that becomes
  disabled stays chosen and lit.
- **A press on a disabled button** plays `UI_error` and does nothing else
  (`cTSWinBtn`, `0x5e4478`).
- **A sort switch** (F2, `0x4cf3af`) and **Back** (`0x4cf3c8(0)`) leave
  the category, and the next category press starts at subcategory 0 again.
- Nothing auto-selects the first enabled button. Nothing restores the last
  choice, and nothing gives a tooltip or other feedback for a disabled
  button.

**The port.** It already does all of this:

- `BuyState::apply(BuyCategory)` sets subcategory 0.
- The layout's `selected` is `subcategory == sub`, whatever `enabled`
  says.
- `Hud::press` plays `ERROR` for a disabled button and drops its command
  (`hud/pointer.rs`).

No change was needed.

**Test** (`game/tests/buy_subcategory_selection.rs`), on the open pack,
where by function only button 7 is enabled:

1. A category press chooses subcategory 0, and its disabled button is lit.
2. Pressing a disabled button errors and keeps that choice.
3. Choose button 7, go Back, and press the category again: the choice is
   subcategory 0 once more.

## 3. Portraits and line counts in `sims-game` (#775)

**Line counts.** `0x60b793` is the font's vtable slot `+0x64`, so a call to
it shows as no direct `call`. #775 ported it as `Font::line_count`, which
the dialog text box (`sims-ui`) uses. `sims-game` lays out no 1.91 text
box. Its only `Font::wrap` is the port's own status band
(`Hud::status`), whose width is at least 16, never the 0 that
`line_count` special-cases. Nothing to change.

**Portraits.** `0x4e92a8`, the atlas builder that `Faces::portrait`
ports, has eleven callers. Two are windows for which `sims-game` hands
`sims-ui` the bare face (`Faces::face`, the 35×41 cut) instead of the
atlas cell, and a third is a window with no `sims-game` site traced:

- **The phone book** (`cWinPhoneBook`, `0x5221d0`).
  - `0x523245` and `0x5232d5` store the atlas.
  - `0x522a6c..0x522ab7` blit its top-left 45×45 cell (source
    `(0, 0, 45, 45)`) one to one at the window's `(+10, +10)`.
  - The port's `PhoneBookEntry::portrait` (`special_panels.rs`) is
    `Hud::face`.
- **The family bin's member buttons** (`0x5435ab`). They give the atlas
  to the member's button through its `+0x19c`, the button's state cells,
  and size it with `0x4ec0a0` and `0x4ec07f(45)`.
  The port's `FamilyMemberPortrait::portrait` (`neighborhood/mod.rs`) is
  `Faces::face`.
- **A neighborhood window's member buttons** (`0x549936`). They take the
  atlas the same way, sized with `0x4ec0a0(0x69)` and `0x4ec07f(0x55)`.
  No `sims-game` site is traced to that window. Outside its tests the
  crate reads `Faces::face` only for the two windows above, the lot
  popup's fallback below, and the open pack's check for a starter Sim
  still needing a portrait (`hud/open.rs`), which draws nothing. So
  whatever ports that window does not hand it the bare face.

**Boundary.** The `sims-ui` widgets that draw these
(`phonebook.rs`, `family_bin.rs`) do not blit at 1.91's rects. They
aspect-fit or scale the image into an inset well over their own backing.
Passing `Faces::portrait(art, guid, 0)` from `sims-game` alone would draw
the template's border scaled into that well, which is no closer to 1.91.
The fix is one change across both crates:

- `sims-game` passes the atlas cell;
- `sims-ui` blits it 1:1 at `(+10, +10)` (phone book) and as button state
  cells (family bin).

It is left for a `sims-ui` wave.

The lot popup's member thumbnails (`lots_and_families.rs`) read `BMP_`
2004 one to one (`0x550b02`), as before, with the face as the fallback.
The dialog icon (`0x4363d1`) is built in `sims-ui`, with the atlas cell
since #775. The HUD's portraits (`hud/draw.rs`) and the queue's person
icons (`queue.rs`) also draw `Faces::portrait` in `sims-ui`. The remaining
callers (`0x4767aa`, `0x4768e0`, `0x48e05c`, `0x4ea26f`, `0x51cf4c` and
`0x5216fb`) are not identified here.

## 4. The ground pick reads the terrain the frame shows (Wave 13 §1)

The pointer pick (`Game::under` → `pick::at_over` → `pick::ground`) reads
the camera, depth and IDs of the frame last drawn. It read
`Game::lot_shape` as it is now, though. A terrain edit, a tick's light
change, a restore or a co-op snapshot replaces that shape at once. So
between the edit and the next draw, a pixel without depth found its ground
point on the new heights against the old frame.

`Game::set_lot_shape` now replaces the shape at every one of those sites,
eight in all. The first replacement after a draw keeps the shape that draw
used in `drawn_shape`, a move with no copy. `draw_frame` clears
`drawn_shape` when it records `drawn_camera`. `Game::under` reads
`Game::drawn_shape()`: the kept shape, else the current one.

The wall, floor and wallpaper previews (`build_preview_shape`) are built
from the lot's world, so their terrain matches the lot's and the pick
need not follow them.

The sprite pick's depth classification reads the same shape: `pick::place`
measures a depth sample's height above the terrain (`0x4b07b3`) from the
drawn shape's corner heights, not the world's array 0. The two hold the
same heights whenever the shape is current, since `sims_render::Lot`
copies array 0 as it is.

**Test** (`game/tests/drawn_terrain.rs`):

- Raising the terrain moves the ground point under a lot pixel.
- After a draw, any number of shape replacements leave the pick on the
  drawn terrain.
- The next draw moves it to the new terrain.
- Through `Game::under` itself: over a sampled grid of the frame, raised
  terrain would pick other objects, and after the edit `Game::under`
  still picks what the frame shows.

## 5. The held door and window offsets (`0x487241`): nothing to port

`0x487241` runs on a view change with an object in hand in modes 3 and 4.
It sets the held sprite's offset (`+0x50`/`+0x54`) from the dwords
`0x6e57c0`, `0x6e57c4`, `0x6e57c8` and `0x6e57cc`:

- shifted right by 2, 1 or 0 for zoom 1, 2 or 3;
- negated by the quarter turns between the view's rotation and the held
  wall part's direction.

The whole image holds those four addresses only at the twelve reads in
`0x487297..0x4872ed`. No instruction writes them, takes their address or
writes them through a nearby base. The neighbours `0x6e57bc` and
`0x6e57d0` are separate scalars. All four are 0 in the image, which was
dumped from a running game. So the offset is always (0, 0) in 1.91, and
the port, which draws the held sprite with no offset, already matches.
Item 14's residual is closed with no code.

## 6. The door/window Control drag (`0x485a43`): the boundary

**What 1.91 does.** With Control held (`VK_CONTROL`, `0x485a43`,
`0x486502`) in mode 3 or 4, the tool sets `+0x79`. With `+0x77` also set:

- **The pointer's move** (`0x485a8b..0x485b08`):
  1. hides the held sprite (its virtual `+0x50(1)`);
  2. finds the wall cell under the pointer (`0x4a6885`), then the door
     (type 2, mode 3) or window (type 3, mode 4) on it (`0x4a68a5`);
  3. marks that object with bit 4 (`0x486d95(id, 1)`).
- **The press** (`0x48654d..0x4866b7`), on the object found:
  1. keeps it only if its GUID is in build list 0 or 1 (`0x6e57a8` or
     `0x6e5790`, `0x48692b`);
  2. checks it can be deleted (virtual `+0x70`);
  3. refunds its resale value (`0x43219a`): nothing without `+0x78`, ×0.8
     rounded with `+0x77` (`0x667cc8`, `0x636128`);
  4. pays the refund (`0x4929fb`);
  5. records an undo of kind 3 (`0x48ba19`).

  So Control-click with the Door or Window Tool sells a door or window
  from the wall while the new one stays in hand.

**Why it is not ported here.**

- The press changes the simulation. The port's only way to sell is
  `Lot::buy_sell`, which sells the cursor's own held object. A sale of
  another object while one is held, with its own refund and undo record, is
  a new `sims-vm` entry.
- The wall-cell finder `0x4a68a5` is not ported anywhere.
- Co-op could carry the sale as the existing `SellObject` command, with no
  `PROTOCOL_VERSION` bump, once `sims-vm` gives it the same refund and
  undo.
- The hover half alone (bit 4, the hidden held sprite) could live in
  `sims-game`, but it would mark an object that a press does not sell. It
  is left with the press.

`Game::pointed` and `ctrl_held` keep saying the drag is not ported.

## Verification

- `python3 scripts/check_repository.py --history HEAD` = 0
- `cargo fmt --all -- --check`
- `cargo clippy --release --workspace --all-targets -- -D warnings`
- Four rustdoc builds with `RUSTDOCFLAGS="-D warnings"`:
  - `--locked --workspace --no-deps`;
  - `--document-private-items`;
  - `sims-game --no-default-features`;
  - `sims-game --no-default-features --features sound`.
- `cargo test --release -p sims-game`, with `SIMS_*` unset and with
  `SIMS_INSTALL` + `SIMS_RATCHET`. The ratchet passes 28/28, and
  `ratchet.txt` is unchanged.
