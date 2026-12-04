# The held object's grab offset, the map keys' sounds, the export's pictures and the build tools' presses

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only.
- **Follows:** the `sims-game` follow-ups recorded in
  [the portrait atlas and destination picker entry](20261204-sims-ui-portrait-atlas-dest-picker-and-residuals.md),
  [the bob reload and render residuals entry](20261204-sims-people-s4-bob-reload-and-sims-render-residuals.md)
  and the residuals of
  [batches 4, 5 and 6 of the interface sounds](20261203-sims-game-ui-sounds-batches-4-5-6.md).
- **Corrects:** the key handler table in
  [the portrait atlas and destination picker entry](20261204-sims-ui-portrait-atlas-dest-picker-and-residuals.md)
  (see (b)).

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` stays 12 and `ALBUM_FORMAT`
stays 2. The co-op wire is unchanged. The ratchet's 28 scenes are
byte-identical and `ratchet.txt` is unchanged.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

## (a) The held object's grab offset

The object tool (vtable `0x667cd0`) keeps the pointer's offset from the
held object at `+0x50`, `+0x54`. `0x487241` sets both to 0, and returns at
once when the tool holds nothing (`+0x3c`). Three paths call it:

| Path | 1.91 | Port before | Result |
| --- | --- | --- | --- |
| A zoom while holding | signal `0xf9` → the current tool's `+0x70` (`0x4a86e0`) → `0x492c0c` → `0x487241` | offset kept | **Ported** |
| A view rotation while holding | signal `0x84` (`0x4a7fc6`) → the current tool's `+0x74` (`0x4a83c4`) → `0x492c0c` → `0x487241` | offset kept | **Ported** |
| A release that cannot place the object | `0x486861`: when `dx² + dy² > 4` from the press (`0x486882`, `jle` at `0x486885`), `0x487241` | offset kept | **Ported** |

A scroll sends neither signal, and keeps the offset. `Game::move_camera`
clears the offset when the zoom or the rotation changed and an object is
held. `Game::commit_buy` now takes the press point. It clears the offset
when a refused release (invalid cursor or a failed placement) is more than
2 pixels from the press. Exactly 2 pixels (`dx² + dy² == 4`) keeps it.
The native release then calls the tool's `OnMouseMove` (`+0x1c`) at the
release point (`0x4868fc`), so the held object moves to the pointer
without the offset at once. The port hovers the release point again when
it drops the offset.

Tests: `game::tests::grab_offset` (three tests).

## (b) Escape and Enter on the map screens

**Correction.** The earlier entry said Old Town and Magic Town have no key
code of their own and use the base handler `0x5dd823`. That is wrong. Six
screens have their own handler, and each one tests Escape (`0x1b`):

| Screen | Handler | Escape acts in modes (`+0xd4`) | Escape calls |
| --- | --- | --- | --- |
| Downtown | `0x54c985` | 1..3 | the setter `0x54c221(0)` |
| Magic Town | `0x554de2` | 1..3, 5 | the setter `0x55452a(0)` |
| The main map | `0x55c5c2` | 1..3, 5 | the setter `0x55b2ab(0)`; mode 1 also calls `0x558fc4(0)` |
| The classic map | `0x56220a` | 1, 2 | the setter `0x5617a5(0)`; mode 1 also calls `0x560644(0)` |
| Studio Town | `0x566cb4` | 1..3 | the setter |
| Vacation | `0x56b934` | 1..3 | the setter |

Each returns 0 at once while a busy flag is set. Every other key, Enter
(`0x0d`) included, goes to the base `0x5dd823`, which forwards it to the
focused child (`+0x40`). The exceptions are the arrows (`0x25..0x28`),
which every screen but the classic map scrolls itself, and the main map's
digit keys `1`..`7` (`0x55d737`). The classic map's handler tests only
Escape.

No handler plays a sound. The only sound on these paths is
`UI_Nhood_bdoze_cancel` (`0x6cda6c`, through `0x57a54c`), played by a
setter as it leaves Bulldoze: Downtown `0x54c275`, Magic Town `0x554582`,
the main map `0x55b328` (Bulldoze or Rezone), the classic map `0x5617e3`,
Studio Town `0x56659b` and Vacation `0x56b1fa`. Escape plays it once. The
bar's Bulldoze button plays it twice on a destination
(`neighborhood::ui_sounds::bulldoze_toggle`).

| Item | Port before | Result |
| --- | --- | --- |
| Escape on the destination picker | `UI_click`, or `UI_error` when the VM took no answer | **Fixed**: answers with no lot, silent |
| Enter on the destination picker | `UI_click`, or `UI_error` when the VM took no answer | **Fixed**: answers the hovered lot, silent; nothing with none hovered |
| Escape leaving Bulldoze (or the main map's Rezone) | silent | **Ported**: one `UI_Nhood_bdoze_cancel` (`neighborhood::ui_sounds::escape_mode`) |
| Escape in any other mode | silent | kept |

The port's destination picker has no Bulldoze mode, so its Escape stays
silent.

Tests: `game::tests::ui_sounds::the_destination_pickers_enter_and_escape_are_silent`,
`neighborhood::tests::ui_sounds::escape_leaves_a_tool_mode_with_one_cancel_and_never_clicks`
and, with an install, `the_map_escape_plays_one_cancel_through_the_shell`,
which presses Escape on a real map shell and counts the cancels.

**Not changed.** In the Normal mode the port's Escape goes back to the home
map or opens the quit dialog. The native handlers do nothing there. That is
not a sound question, so it is left as it is. What the focused child does
with Enter was not read. The port's picker answers the hovered lot.

## (c) The family web export's pictures: the boundary

The port has the export path: `html_export::export_family_and_neighborhood`,
called after a save from `neighborhood/lot_saves.rs` and on eviction from
`lots_and_families.rs`. It writes HTML pages only, with no pictures.

1.91 writes each member's face and full-body JPEG beside the pages. The two
page writers `0x4dcaf0` and `0x4dde45` call `0x4dc8ce`, which calls
`0x4eae51` at `0x4dcab9`. That calls `0x4e80af`, the only caller of
`0x592e07`, which renders the posed Sim into a `200×440` rectangle and
finishes it at `100×220`.

`sims_people::full_body::finish_full_body` ports only the finish
(`0x5934f3..0x593775`): recentre, aspect and resample. It needs the
rectangle's pixels as input. It is **not wired**, because two pieces are
missing:

1. The posed render (`0x592e07..0x5934ee`: camera, pose and lights). It
   belongs to `sims-people` and is not ported. Without it there is nothing
   to finish.
2. A JPEG writer for the stills. The workspace has none.

Calling `finish_full_body` on a picture the port draws some other way (the
Create-a-Family turntable, for example) would write pictures 1.91 does not
make. So the export stays HTML only until the render is ported. The wiring
point is in `export_family_and_neighborhood`, per member, after the page
writer picks its template. Nothing in `sims-game` changes for this item.

## (d) The Wall, Pool and Water presses

The press handlers are Wall `0x48af6f` (vtable `0x667e78`), Pool `0x48effb`
(`0x667fa4`) and Water `0x497774` (`0x66822c`). `UI_bld_dragtool_mousedown`
is played through `0x57a54c`.

| Press | 1.91 | Port before | Result |
| --- | --- | --- | --- |
| Wall, building | the drag press (`0x48b1c4`) | the drag press | kept |
| Wall, demolishing (`+0x6c == 1`) | silent (`0x48b1a4..0x48b1cc` jumps past it) | the drag press | **Fixed** |
| Pool or Water on an upper floor | message `0x1f`, no sound (`0x48f017..0x48f28f`, `0x497790..0x497a08`) | `UI_error` | **Fixed**: silent |
| Pool or Water with the tile or its `+[1, 1]` corner outside the lot's inner edge | message 1, no sound, before any check (`0x48f085..0x48f0f6` → `0x48f286`; Water `0x497807..`) | the drag press, or `UI_error` | **Fixed**: silent |
| Pool or Water digging that changes a tile | the drag press when the tile count `+0x48` is not 0 (`0x48f265..0x48f27f`, `0x4979de..0x4979f8`) | the drag press | kept |
| Pool or Water digging that changes nothing, such as a tile already dug | silent: the count is 0 (`0x48fa06`, `0x4980b2`) | the drag press | **Fixed** |
| Pool or Water digging that is refused, or that the household cannot pay for | the tool's limited `UI_error` (`0x48fa7b`, `0x498310`; from `0x48f175`, `0x4978ee`) | the drag press | **Fixed** |
| Pool or Water removing | silent, refused or not (`0x48fe8b`, `0x498127`) | the drag press | **Fixed** |

Pool and Water are two tools (9 and 10 in `0x4847cf`'s array), so each
has its own limiter. The port decides the press in `water_press` from the
press's tile and its one-tile plan: whether the tile and its `+[1, 1]`
corner are inside the lot's inner edge (`1..=size-2`, the bounds the plans
use), removing, whether the tool has already dug the tile
(`sims_vm::is_pool_tile`, `is_water_tile`), whether the plan is valid and
affordable, and whether it changes a tile. The port's planners call a
plan that changes nothing invalid, so the already-dug test tells that
case apart from a refusal.

Tests: `game::tests::ui_sounds::the_wall_pool_and_water_presses_follow_their_handlers`,
`a_press_on_an_already_dug_tile_is_silent` and
`each_build_tool_errors_once_in_400_ms`. The level-2 check in
`game::tests::hotkeys::build_ground_tools_refuse_level_two_and_fire_blocks_press_build`
now expects silence from Pool and Water.

## Residuals

- **Wall refusals.** 1.91's Wall press refuses an off-lot or invalid tile
  (`0x484a6e`, `0x4887a4`: message 1) and a missing upper-floor support
  (message `0x20`), each with the tool's limited `UI_error`. The port
  clamps the wall's corner to the lot and has no press-time support check,
  so these do not happen.
- **Pool and Water refusals.** The port stands in the plan's validity for
  the native build checks `0x48fa7b` and `0x498310`. A refused or
  off-lot press still starts the port's drag. 1.91 starts no drag then.
- **The export's pictures.** See (c).

## What would reopen this

- A live capture that shows a sound on a map key or a grab offset kept
  across a zoom.
- Porting the posed render (`0x592e07..0x5934ee`), which would let (c) be
  wired.
