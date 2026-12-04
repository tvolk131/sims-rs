# The panel buttons click and error, the pie and the queue sound, and sprite picks are locked in

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only.
- **Follows:** batches 2 and 3 of
  [the 1.91 interface sound audit](20261203-ui-sound-events-191-xref-audit.md)
  (L2–L7, X1–X4, C1, C2).

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. The co-op wire
is unchanged. The ratchet's 28 scenes are byte-identical and
`ratchet.txt` is unchanged.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

| Item | 1.91 | Port before | Result |
| --- | --- | --- | --- |
| L6, C1: an enabled panel button's press | `UI_click`, event 1 through the mask (`0x5e44a8`) | Options tabs and toggles only, plus the roof and walls | **Ported** for every button of the panel |
| X1: a disabled button's press | `UI_error`, event 8 (`0x5e4486`) | silent | **Ported** |
| Pause, speed and help buttons | mask 0 (`0x538d23..0x538fd7`): no button sound | silent | kept |
| X2: the panel expands | `UI_whoosh` from `0x4cfc75(state, 0)` (`0x4cfca6`), only on expand | a click on every toggle, no whoosh | **Ported** |
| X2–X4, C2: keys | press no button, so never click | F1, F2 and F10 clicked | **Ported** |
| An Options action, pressed and let go | one click, at the press: no other `0x5e4855` call plays a sound under mask 9 | a click at the release only | **Fixed**: one click, at the press |
| L7: the Buy catalog popup comes up | `UI_whoosh` (`0x5083e3`) unless already up | silent | **Ported** for Buy |
| L5: the pie appears, highlights, selects | `0x5eba1b`, `0x5eb598`, `0x5eb426` | silent | **Ported** |
| L2: a pie pick the lot takes | `UI_queued` (`0x48de12` → `0x4d2cb7`) | silent | **Ported** |
| L3: a queue icon appears | `UI_queued` (`0x4d2aae` → `0x4d2cfd`, `0x4d2d9c`) | silent | **Ported** |
| L4: a pie pick the lot refuses | `UI_error`, at most once in 400 ms (`0x48de48` → `0x492a72`) | silent | **Ported** |
| Sprite picks on interior pixels | the object drawn there | agreed | **Locked in** by test |

## (a) The panel buttons

Every button of the lot panels is a `cTSWinBtn` (constructor
`0x5e3844`). Its press handler `0x5e4478` plays through `0x5e4855`,
which tests the event against the button's mask at `+0x150` (default 9,
set at `0x5e38a9`):

- a disabled button (`+0x168 == 0`) plays event 8, `UI_error`
  (`0x5e4484..0x5e4486`), and hands the press to its parent;
- an enabled one plays event 1, `UI_click` (`0x5e44a4..0x5e44a8`);
- the press handler's third call plays event 2 (`0x5e45f8..0x5e45fc`),
  and the hover's plays event 4 (`0x5e46d1..0x5e46d5`). Mask 9 has
  neither bit. These four are `0x5e4855`'s only callers.

The control panel's pause, normal, fast, ultra and help buttons clear
their mask to 0 (`0x538d23..0x538fd7`). They make no button sound at all,
enabled or not. Their speed sounds are the move's
([PR #758](20261203-sims-game-moving-pick-depth-and-speed-sounds.md)).

`Hud::press` now finds the item a press lands on by `sims_ui`'s own hit
rule (`pressed_item`): each item with a command, and each button, is
given a stand-in command naming it, and `hud::press` names the hit. Then
`button_sound` decides the sound:

- a button, checkbox, radio or portrait: `UI_click` if it has a command,
  otherwise `UI_error`;
- the speeds and help, by id: nothing;
- the money box (`+0x108`, enabled at `0x5390e2`), laid out as an area
  with `OpenBudget`: `UI_click`.

The sound plays before the press is handled. A refused press still
clicks, as 1.91's enabled button does whatever its parent then does
with it.

A mode button laid out before its mode was locked (an editing lot, a
visit, an emergency since the last redraw) is the disabled button it now
is. It plays `UI_error` and nothing else (X1). The same holds for the
Buy button's sort and the Build button's own-mode press.

### Panel collapse and expand (X2)

`0x4cfc75(state, force)` plays `UI_whoosh` only when the state changes,
`force == 0`, and the panel expands. The port now whooshes in each of
these cases:

- the Live button in Live Mode expanding the panel;
- the mode, camera, sort and own-mode buttons on a collapsed panel,
  which expand it first (`0x53a54d..0x53a55e` for the camera);
- F1 in Live Mode, and F2, F3, F4, F5 and F10 on a collapsed panel.

In co-op a Live, Buy or Build switch waits for the session, so the panel
expands only when the session takes the mode. The whoosh plays then
(`Game::coop_expand_whoosh`), once, when the session takes a mode one
of the local presses still in flight asked for: two presses before the
first commits expand the panel once. A mode the player did not press
for (a restore, a fallback) is silent.

The collapse is silent. The keys press no button, so the click that
`toggle_panel` and `hotkey_mode` used to play is gone. That covers F1
in Camera Mode (X4: no sound call on `0x4d1826..0x4d1869`) and F2's sort
(X3: `0x4cf3af` → `0x4cf3da` calls nothing). The camera keys (C2) stay
silent.

The Build button in Build Mode and the Options button in Options Mode
set their own mode (`0x4cea5d`), which returns at once. On an expanded
panel they only click. The HUD leaves its controls as they are, but
the press still reaches the game: in co-op it submits the mode again,
so a press made while a switch away is pending wins it back. In Camera Mode the Live button goes back to Live
Mode, the panel as it is, with a click.

### The Options actions

The Options action buttons (Save, Neighborhood, Quit, Reset Tutorial)
are held at the press and act at the release inside them (`0x514170`,
`0x5e45d2..0x5e45f3`). The port clicked at the release. With the press
now clicking, that made two. No button sound call is left for the
release (the four above). The Options panel's action code around
`0x514170` makes no sound call either: there is no call to `0x5e4855`,
`0x579ea2` or `0x57a54c` from `0x513000` to `0x516000`. The release
click is dropped (`Hud::release_options_action`).

## (b) The pie menu and the queue

- **Appear (L5):** `open_menu` plays `UI_piemenu_appear` when it puts
  the menu up. That is the menu window's show (vtable `+0x254`,
  `0x5eba03..0x5eba1b`). A submenu opening (`0x48da4f`) and the first
  menu shown again on the way back (`0x48db38` → `0x48d8d0`) each call
  that show again, so `Hud::release_menu_keeping` plays it on every
  `Release::Stays`. The keys reach the same show: Tab's paging
  (`0x48dac2` → `0x48d8d0`) and Escape's way back from a submenu
  (`0x48daf4` → `0x48db38`) play it too (`Game::pie_key`).
- **Highlight (L5):** `Hud::hover` plays `UI_piemenu_highlight` when the
  highlighted entry changes to another entry (`0x5eb598`). Moving to the
  dead zone or staying on the same entry is silent.
- **Select (L5):** `Hud::press_menu` plays `UI_piemenu_select` when a
  press lands on a highlighted entry (`0x5eb40f..0x5eb426`).
- **Queued (L2):** `order` plays `UI_queued` for a pick the lot takes
  (`Lot::pick` or `Lot::queue_interaction` answering `Ok(Some(_))`).
- **Error (L4):** `order` plays `UI_error` for a pick the lot refuses,
  unless it played 400 ms ago or less on the interface clock: it can
  replay only after more than 400 ms. The
  last time starts at 0 (`Game::pick_error_ms`, `0x492a72`'s `+4`).
- **New queue icon (L3):** the queue draw plays `UI_queued` once for
  each icon whose action uid was not in the queue last drawn
  (`0x4d2a4a..0x4d2aae`). A pick that queues plays both sounds, as 1.91
  does. The queue draws only in Live Mode, so only a Live frame counts
  (`Hud::queue_shown`): an action queued while the queue is hidden (a
  co-op pick that commits while Options is open) sounds when its icon
  first shows.

The co-op pick sends a command and plays no L2 or L4 sound, since the
result is not known at the send. The new icon's L3 sound still plays
when the queue shows it.

## (c) The Buy popup (L7)

`cWinCatalogPopup::Show` (`0x508387`) whooshes when it is put up and
was not already up (vtable `+0x38`, `0x5083b3..0x5083e3`).
`Game::layout_buy` whooshes when the card's layout goes from none to
some.

Choosing another item while the card is up drops the old selection and
lays the card out again within the one press. The card counts as up
(`Game::buy_popup_up`) once a press has laid it out, and stays up until
a frame is drawn without it, the mode changes, a lot loads, or a
co-op snapshot is restored. Changing
the item is silent, however many presses come before the next frame.
The card coming up after it was put down whooshes.

## (d) Sprite picks agree on interior pixels

`game/tests/pick_clickability.rs` sweeps every view, with objects marked
moving:

- 3 zooms × 4 rotations × walls up, cutaway and down;
- 36 views on the open pack, and 36 on the installed Goth lot.

For each pixel the canvas ids as an object's (not a person's), it
compares `Game::under` with the drawn id. A pixel is *interior* when its
3×3 neighbourhood is the same object and its drawn depth unprojects onto
that object's own tile.

| Fixture | Zoom | Interior misses / pixels | Edge misses / pixels | Off-footprint misses / pixels |
|---|---|---:|---:|---:|
| Open pack | Far | 0 / 36,186 | 2,739 / 25,356 | 8,109 / 39,915 |
| Open pack | Medium | 0 / 183,756 | 5,184 / 50,780 | 30,087 / 157,735 |
| Open pack | Near | 0 / 308,922 | 4,080 / 45,622 | 32,124 / 240,888 |
| Installed | Far | 634 / 280,868 | 13,332 / 187,188 | 1,803 / 2,300 |
| Installed | Medium | 3,747 / 691,311 | 22,263 / 289,953 | 5,934 / 7,683 |
| Installed | Near | 3,649 / 1,020,534 | 15,696 / 237,180 | 10,799 / 11,539 |

The test asserts the following:

- **Open pack:** zero interior misses, at least 2,000 interior pixels
  per view, and at least 100 interior pixels per object marked moving.
- **Installed lot:** at least 99.55% interior agreement (measured
  99.597%), at least 19,000 interior pixels per view, and at least one
  view with a moving object.

Making `MovingDepth::get` ignore its saved rectangles fails the
open-pack sweep on 46,589 interior pixels.

No pick bug in `sims-game` was found. The misses that remain come from
two causes outside this crate:

- **Edge pixels:** a sprite's edge pixel can unproject onto a
  neighbouring tile. The sprite walk (`crates/sims-vm/src/pick.rs:76`)
  then never reaches the object. On the installed lot, object 139's
  tile, for one, is outside the walk. This is consistent with 1.91's
  rectangle and tile walk. Exact parity at those pixels is unverified.
- **Off-footprint pixels in the open pack:** the open-pack generator
  (`crates/sims-antics/src/art.rs:81`) writes a top-relative Y offset
  into the bottom-relative field. The renderer
  (`crates/sims-render/src/scene/objects.rs:244`) subtracts the frame
  height, so the sprite draws one frame height too high (44 px for
  object 2 at Far), while its depth anchor stays put. The test checks
  that each of objects 1–20 has a pixel that lands on its own tile when
  lowered by its frame height.

The installed lot's off-footprint misses are the same rectangle and tile
walk at work: tall sprites whose upper pixels unproject behind their
tile.

## Tests

- `game/tests/ui_sounds.rs` (open pack, install-free):
  - **`every_panel_press_plays_its_table_row`:** the table. In 12 states
    (each mode expanded and collapsed, each Options tab, Camera Mode),
    it checks that the table lists exactly the items the panel lays
    out. It then presses each from a fresh game and asserts the exact
    interface sounds, the speed moves aside: more than 200 presses.
  - **`help_balloon_triggers_are_silent`:** the needs meters' help
    areas make no button sound.
  - **`a_stale_mode_button_errors_without_a_click`:** X1.
  - **`the_keys_never_click_and_whoosh_only_when_they_expand`:** F1–F5,
    F10 and the camera keys in 22 cases.
    Each press's button sound must come at the press, none at the
    release.
  - **`the_pie_appears_highlights_selects_and_queues`:** L5, L2, L3.
  - **`a_submenu_and_the_way_back_each_appear`:** L5 for a submenu,
    the way back, Tab and Escape.
  - **`a_queue_icon_sounds_when_it_first_shows`:** L3 with the queue
    hidden in Options.
  - **`a_refused_pick_errors_once_in_400_ms`:** L4 at 0, 400 and 401 ms.
- `game/tests/coop_resync.rs`:
  **`coop_mode_switch_whooshes_when_the_session_expands_the_panel`:**
  the co-op expand whoosh comes at the commit, not the press, and once
  for two presses in flight.
- `tests/integration/sound.rs` (needs `SIMS_INSTALL`):
  - **`the_buy_popup_whooshes_when_it_comes_up`:** L7, with and without
    a frame between presses, and across a mode change. The open pack's
    catalog has no items.
  - **`the_panels_interface_sounds_play`:** every sound above is the
    install's.
- `game/tests/pick_clickability.rs`: section (d).
- `game/tests/interface_pass.rs`: the stale comment noted by
  [#757](20261203-sims-ui-overhead-sound-kind-tutorial-167ms-anchored-layout.md)
  now says that a sound kind keeps the box already up. With no box up it
  would show its yellow number (`0x4d3516`).

## Residuals

- **Buy and Build catalogue buttons, and the camera strip's buttons:**
  `buy_layout.press`, `build_layout.press` and `camera_panel.press`
  return before the button sound, so they do not click yet.
- **Help triggers:** the help balloon triggers (need meters, signs,
  report card, job gadgets, relations, interests) and the inventory
  items make no button sound. Their window classes were not checked.
- **The Options volume sliders** (`cTSWinSlider`) make no sound. Their
  class was not checked.
- **Build popup (L7):** the Build catalogue's popup (`0x529c5e`,
  `0x529f2b`) does not whoosh yet.
- **When the popup shows:** 1.91 puts the popup up from the catalog
  button's hover (message 0x13, `0x500f9b..0x500fdf`). The port shows
  it for the chosen item.
- **Collapsed state:** the port remembers Live Mode's collapse apart
  from the other modes' (`live_panel_expanded`), while 1.91 keeps one
  state. F1 from a collapsed Buy panel expands the panel in the port,
  without a whoosh.
- **The camera button in Camera Mode** closes the strip in the port,
  with its click. In 1.91 it is a no-op.
- **Co-op picks** play no L2 or L4 sound.
- **Stale doc comment:** `sims_ui::pie::SOUNDS`'s doc still says
  `sims-game` does not play the sounds. That is a `sims-ui` comment, out
  of this change's scope.
- **Later batches:** batches 4–6 of the audit (B1–B3, O1–O2, N1–N8) are
  not part of this change.
