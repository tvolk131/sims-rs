# The build and buy tools, the text fields and the neighborhood sound as 1.91 does

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only.
- **Follows:** batches 4, 5 and 6 of
  [the 1.91 interface sound audit](20261203-ui-sound-events-191-xref-audit.md)
  (B1–B3, M7, O1, O2, N1–N8), after
  [batches 2 and 3](20261203-sims-game-ui-sounds-batch2-3-and-clickability.md).

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` stays 12 and `ALBUM_FORMAT`
stays 2. The co-op wire is unchanged. The ratchet's 28 scenes are
byte-identical and `ratchet.txt` is unchanged.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

## (a) Batch 4: the build and buy tools

| Item | 1.91 | Port before | Result |
| --- | --- | --- | --- |
| M7: the 400 ms limits | five limiters per tool, each with its own last time (`0x492a72`..`0x492b36`) | one shared time per sound, Buy Mode only; build tools unlimited | **Ported**: one time per tool and sound |
| B1: the held object turns to the pointer | `UI_object_rotate`, limited (`0x485dce..0x485dd7` → `0x492b36`) | silent | **Ported**, local and co-op |
| The `,` and `.` keys turn the held object | no sound (`0x486ca2..0x486cbf`) | silent | kept, now tested |
| B2: the Level tool commits | `Ui_terrain_level` (`0x485050`), unlimited | the drag tool's press and release | **Ported** |
| B3: a Raise or Lower step | `Ui_terrain_raise` / `Ui_terrain_lower` by the step's way (`0x491f63..0x491f80`), unlimited | the drag tool's press and release | **Ported** |
| The grass tool | only a limited `UI_error` | the drag tool's press and release | **Fixed**: silent on success |
| Floor and Wallpaper removal | silent at the press; a limited `UI_archtool_delete` at the release, whatever it refunds | the drag press, then `UI_moneyback` on a refund | **Fixed** |
| Floor and Wallpaper room fill | the drag tool's press only | the drag press and release | **Fixed** |
| Floor and Wallpaper presses that cannot lay | the limited `UI_error` (`0x48888e`, `0x48a15c`) | the drag press | **Fixed** |
| Wall demolition | a limited `UI_archtool_delete` (`0x48b590..0x48b592`) | `UI_moneyback` on a refund | **Fixed** |
| Pool and Water removal | the limited `UI_buy_moneyback` on a refund, else `UI_archtool_delete` (`0x48f3d3..0x48f427`, `0x497acf`/`0x497ad9`) | `UI_moneyback` on a refund | **Fixed** |
| The build tools' refusals | the tool's limited `UI_error` | unlimited `UI_error` | **Ported** |
| A catalog item the household cannot afford | the object tool's limited `UI_error` (`0x5066b2..0x5066c3`) | unlimited | **Ported**, Buy and Build |
| Buy and Build catalog buttons and item cells | `cTSWinBtn`s: `UI_click` at the press, `UI_error` for a disabled button | silent | **Ported** |
| The camera strip's buttons | `cTSWinBtn`s: `UI_click` at the press, `UI_error` for a disabled one; the release is silent | a click at the release | **Fixed** |

### The limiters (M7)

The tool manager (`0x4847cf`) holds 12 tools, made once at
`0x484486..0x484717` and kept. Their indices are:

| Index | Tool | Made at |
| --- | --- | --- |
| 0, 1 | Raise, Lower (one class, `+0x50` = 1 or −1) | `0x484539`, `0x484570` |
| 2 | Wall | `0x48addd` |
| 3 | Wallpaper | `0x489e37` |
| 4 | Floor | `0x488588` |
| 5 | Level (its commit at `0x484f2d`) | `0x484c14` |
| 6 | the Live Mode pick | `0x48c5f6` |
| 7 | the object tool (Buy and Build) | `0x485780` |
| 8, 11 | two tools whose only sound is a limited `UI_error`; the grass tool is one of them | `0x4922ef`, `0x4847ee` |
| 9 | Pool | `0x48e8ea` |
| 10 | Water | `0x497116` |

The base constructor (`0x49290f`) clears `+4..+0x20`. Each limiter plays
only when the clock `[0x6e54e0]` is more than 400 ms (`0x190`) past its
own field, then stores the clock there:

| Limiter | Field | Sound |
| --- | --- | --- |
| `0x492a72` | `+4` | `UI_error` |
| `0x492aa3` | `+8` | `UI_buy_moneyback` |
| `0x492ad4` | `+0xc` | `UI_moneyback` |
| `0x492b05` | `+0x10` | `UI_archtool_delete` |
| `0x492b36` | `+0x1c` | `UI_object_rotate` |

So a Wall refusal does not hold back a Floor one, and a sale's
`UI_moneyback` does not hold back a purchase's `UI_buy_moneyback`.

The port keeps the same table: `ToolSounds`
(`crates/sims-game/src/game/tool_sounds.rs`), one last time per tool and
sound, made new with the lot, and `Game::play_limited`. It replaces the
Live pick's own time from batch 2 and Buy Mode's three shared times.

1.91 starts each field at 0, against a clock long past 400 ms by the time
any tool is used. The port's clock starts when the lot opens, so a sound
a tool has never played always plays.

1.91 keeps its tools, and so their times, across lot loads. The port
makes the table new with each lot, and keeps it through an in-place
restore (a save loaded over the lot, a co-op snapshot), whose interface
clock runs on: a sound played just before a restore holds back the same
sound for the rest of its 400 ms, as in 1.91.

### Which sound each build tool plays

These are the tools' press and release handlers, read for the sounds
only:

- **Floor.** At the press (`0x488850..0x48888e`):
  - removing (modes 1 and 3) plays nothing;
  - a press that changes tiles plays `UI_bld_dragtool_mousedown`;
  - any other press plays the limited `UI_error`.

  At the release (`0x488a8a..0x488aed`), when anything changed:
  - laying (mode 0) plays `UI_bld_dragtool_mouseup`;
  - a room fill (mode 2) plays nothing;
  - removing plays the limited `UI_archtool_delete`.
- **Wallpaper.** The same, at `0x48a239..0x48a27c` and
  `0x48a566..0x48a59a`. A strip plays the limited `UI_archtool_delete`
  (`0x48a3a9..0x48a3b1`, `0x48a415..0x48a41d`).
- **Wall.** A demolition (cursor mode 1) plays the limited
  `UI_archtool_delete` at the release (`0x48b570..0x48b592`). A build
  plays `UI_bld_dragtool_mouseup`.
- **Pool and Water.** A removal that refunds plays the limited
  `UI_buy_moneyback`; one that does not plays `UI_archtool_delete`
  (`0x48f3d3..0x48f427`, `0x497acf`/`0x497ad9`). Neither tool plays
  `UI_moneyback`.
- **Raise and Lower** (`0x491d47`). Each step that changes the ground
  plays `Ui_terrain_raise` when its height step (`+0x54`) is positive and
  `Ui_terrain_lower` otherwise (`0x491f63..0x491f80`). A step that
  cannot, such as one a wall holds, plays the limited `UI_error`
  (`0x491fd4`).
- **Level** (`0x484f2d`). The commit plays `Ui_terrain_level`
  (`0x485050`), or the limited `UI_error` (`0x48509b`).

None of the terrain tools plays a drag tool sound.

The port commits a Raise or Lower drag once, at the release, so it plays
the step's sound there, once. 1.91 steps on its own while the button is
held: the first step at the press, then one every 100 ms after 400 ms
(`0x491bf6`, `0x491c8d`). See the residuals.

### The held object turns (B1)

`cMoveTool`'s move handler (`0x485a2e`) works out the facing the pointer
asks for once it is dragged past 6 px. When that facing is not the
object's (`0x485da2..0x485dab`), it turns the object (`0x4226bc`) and
plays `UI_object_rotate` through `0x492b36`, whatever the turn made of
it.

The target facing takes off the object's facing offset (`0x434f8d`).
Because of that, an object with an offset is turned again on every move:
the limiter keeps the sound to one in 400 ms.

The `,` and `.` keys turn the object through its own vtable (`+0x4c`)
and play nothing. The only caller of `0x492b36` is `0x485dd7`.

### The catalog and camera strip buttons

The Buy and Build catalogs' buttons and item cells are `cTSWinBtn`s with
the default mask 9. No code sets another mask on them: the only writers
of `+0x150` on a `cTSWinBtn` are its constructor (`0x5e38a9`) and the
pause, speed and help buttons (`0x538d23..0x538fd7`). So a press clicks
before the strip acts on it, and a disabled button errors.

A press on an item the household cannot afford also plays the object
tool's limited `UI_error` (`0x5066b2..0x5066c3`).

The camera strip's buttons (`cWinCamera`) are `cTSWinBtn`s too. The port
clicked at the release; it now clicks or errors at the press, and the
release plays nothing.

## (b) Batches 5 and 6: the text fields and the neighborhood

| Item | 1.91 | Port before | Result |
| --- | --- | --- | --- |
| N1: the map screens' button press | each screen's entry sets the defaults (`0x5e48c5` at `0x54a237`, `0x55170b`, `0x5569a2`, `0x55e901`, `0x564a0d`, `0x568b87`) to `UI_Nhood_click`, and leaving puts `UI_click` back; a disabled button plays `UI_error` (mask 9, `0x5e4478`) | silent | **Ported**: the main bar and the destination bars, filters included |
| N1: the windows over the map | the Family Bin, Create-a-Family, Create-a-Sim, the Credits and the message boxes run modally (`0x5dab4b`) and set no defaults, so they press `UI_Nhood_click` too | silent; the Credits OK played `UI_click` | **Ported** |
| N2: the per-button names | `0x5e4931` at `0x54aaf7` and ten more sites, all `UI_Nhood_click` | silent | **Ported** with N1 |
| N3: a lot rolled over | `UI_Nhood_rollover` on a lot entered (`0x54f14e`): mask 5 in lot mode 0, mask 1 while bulldozing or rezoning | silent | **Ported** |
| N4: Bulldoze on and off | `UI_Nhood_bdoze` / `UI_Nhood_bdoze_cancel` (`0x55b815`, `0x55b328`); leaving Rezone plays the cancel too (`0x55b2ab`) | silent | **Ported** |
| N4: a destination bar's Bulldoze off | the cancel twice: the bar handler (`0x54c1ee` in `0x54c1c9`) and the mode change | silent | **Ported**, twice |
| N4: Bulldoze on a lot with no house | `UI_Nhood_bdoze_cancel`, then `UI_Nhood_bdoze` when the notice closes (`0x558876`, `0x5588a3`); Vacation shows no notice and plays both at once (`0x56a1c1`, `0x56a1d5`) | silent | **Ported**, with the notice's close sound |
| N4: a house demolished, a household evicted | `UI_Nhood_bdoze_demolish` when the bulldozing is confirmed (`0x5588df` and each map's twin); `UI_Nhood_bdoze_evict`, or the demolish when the chained bulldoze is answered Yes (`0x5589ee`, `0x5589ff`); the rezone (`0x558cb7`, `0x558df3`, `0x558e04`) | silent | **Ported**; played once the change is in, so a stale confirmation plays only its failure notice |
| N5: Create-a-Sim's cycle arrows | `UI_CAC_CycleParts` for the body, `UI_CAC_Cyclehead` for the head (`0x546401..0x546448`) | silent | **Ported** |
| N6: a personality point | `UI_CAC_personpts` (`0x563246`), or `UI_nhood_error` with no point left (`0x563221`), both through `0x56324b` | silent | **Ported**, at the press |
| N7: the family name refuses a character | `UI_NHood_error` (`0x546636`, `0x546783`, `0x548894`, `0x5488aa`); its filter (`0x5f298d`, table `0x675574`) is only used for the family name (`0x548930`) | the 20 filtered characters went in, silently | **Ported**; those characters are now refused |
| N8: member portraits | mask 0 (`0x5431e5`; Create-a-Sim's preview, `0x5464dd`) | silent | kept, now tested |
| O1: a typed character refused or the field full | `UI_Error` (filter `0x5f298d`; full `0x5f29c3`) | silent | **Ported**: the cheat console, Edit Bio, the object text prompts, the family name (`UI_NHood_error` there) |
| O2: a paste cut short | `UI_Error` (`0x5f47be`), also when only part of it went in | silent | **Ported**: the dialog and cheat console pastes |

The deciding functions are in `crates/sims-game/src/neighborhood/ui_sounds.rs`
and `crates/sims-game/src/text_field_sounds.rs`. They work from what
`sims_ui` reports, and the shell plays the result.

Where this reading differs from the audit:

- For N4 the audit names the functions, not the sites that play; the
  sites are the ones above.
- For N6 the audit names `0x56324b`, the shared call. The two sounds are
  pushed at `0x563246` and `0x563221`.
- The audit does not have the destination bars' double cancel, Rezone's
  cancel, or the windows over the map inheriting `UI_Nhood_click`.
- O2 plays when a paste is cut short, not only when nothing goes in.
  `sims_ui::dialog::DialogState::paste`'s doc says otherwise; that crate
  is out of this change's scope.

## Tests

All of these run without an install:

- `ui_sounds.rs`, for Batch 4:
  - `the_camera_strip_sounds_at_the_press` presses all eight strip
    buttons.
  - `the_catalog_strips_sound_at_the_press` presses every Buy and Build
    catalog widget.
  - `the_terrain_tools_sound_their_step` covers Raise, Lower, Ctrl
    turning either around, and Level: a silent press and the step's
    sound at the release.
  - `a_blocked_terrain_step_errs_once_in_400_ms` covers a Raise step
    the ground floor refuses.
  - `each_build_tool_errors_once_in_400_ms` checks Terrain, Water and
    Pool, each with its own limiter.
  - `the_floor_tool_lays_with_the_drag_sounds_and_removes_with_a_limited_delete`
    checks the floor tool's press and release sounds and its limit.
  - `turning_the_held_object_by_dragging_plays_the_rotate_sound`
    covers B1, its limit, and the silent key turn.
- In `every_panel_press_plays_its_table_row`, the camera-mode rows now
  expect the sound of the strip button under the press.
- `tool_sounds::tests::each_tool_and_sound_keeps_its_own_time` tests
  the limiter itself.
- For batches 5 and 6, `neighborhood/tests/ui_sounds.rs` covers the bar,
  the destination bars, the Family Bin, Create-a-Family, the cycle
  arrows, the personality bars, the rollover, Bulldoze, Rezone and the
  eviction, and the family-name filter. `game/tests/text_field_sounds.rs`
  covers O1 and O2 in the cheat console, Edit Bio (Return included) and
  the object text prompts.

`tests/integration/sound.rs::every_interface_sound_names_an_event_of_the_install`
needs the install. It looks up every interface sound name the port plays
in the install's `.hot` events, those of batches 5 and 6 included.
`sound.rs::a_catalog_item_clicks_and_an_unaffordable_one_errs` presses a
Goth catalog item the household can afford and one it cannot (the
catalog needs the install).
`tests/integration/neighborhood_sounds.rs` plays the neighborhood's
names through the mixer and drives the main map, the rollover and
Bulldoze with the install.

Three names have no event in the Complete Collection:
`UI_buy_moneyback`, `UI_archtool_delete`, and `UI_object_move`, which
exists only as a `[Track]`. 1.91 names all three too, so it plays
nothing for them either. The test pins that list.

## Residuals

- **Raise and Lower auto-repeat.** 1.91 steps while the button is held,
  playing the step sound each time. The port commits one step at the
  release. Porting the repeat is a tool behaviour change, not a sound
  one.
- **Shift or Ctrl for Lower.** 1.91 turns Raise around with Shift
  (`0x491cd3`: key 0x10 sets `+0x5c`, which flips `+0x54`). The port
  uses Ctrl. This was not changed here.
- **The Wall tool's press.** It has its own conditions
  (`0x48b1bb..0x48b228`), and the port still plays the drag press on
  every press.
- **Pool and Water presses** keep the drag press too.
- **Room-fill strips at the press.** A Shift+Ctrl wallpaper strip
  commits at the press in 1.91 (`0x48a216..0x48a21e`); the port commits
  it, and plays its limited delete, at the release.
- **The object tool's press and release errors.** A press with an
  invalid placement plays 1.91's direct `UI_error` (`0x4860a3`, by the
  flag at `0x6e4acc`). A refused placement at the release plays the
  tool's limited one, as the release handler (`0x4864d0`, vtable slot
  `0x667cfc`) does at `0x486863` and `0x4868d4`. One click on an invalid
  place can so err twice. Whether 1.91's flag and the release refusal
  agree for every placement was not settled.
- **The in-lot destination picker** (the object lot pickers,
  `destination_picker.rs`) keeps its click at the release; its 1.91
  dialog's buttons were not read.
- **Co-op build edits** still play the generic release sound
  (`coop_shell.rs`), and Terrain, Water and Pool are not sent in co-op.
- **Tools 8 and 11.** Which of them is the grass tool was not settled.
  Both have only a limited `UI_error`, so the port keys grass on its own
  limiter either way.
- **Lots are never disabled in the port**, so 1.91's silent press on a
  disabled lot has nothing to stand for. Magic Town's lot picker mode
  (lot mode 2) is not modelled.
- **Escape out of Bulldoze or Rezone** sets the mode directly and plays
  nothing; what 1.91 plays there was not read.
- **The map's rotate buttons and the zodiac badge** are silent; their
  1.91 class was not read.
- **The travel dialog, the save manager, the co-op lobby, the import
  picker and the album** have no 1.91 counterpart that was read, and play
  nothing new.
- **Personality bars** step to the pressed pip in `sims_ui`, where 1.91
  moves one point a press; the sound is the same. Dragging a bar is
  silent.
- **A paste of non-Western characters** into an object prompt's main
  multiline field may err where 1.91 would not: the `hud` interface
  cannot tell that field apart. (Return in a full multiline field errs,
  as in 1.91: `0x5f28b6..0x5f28f9` sends the newline through the same
  insertion and its full check, `0x5f29c3`.)
- **Co-op buy and build sounds play at the submission**, before lockstep
  applies the command: a sale another player's sale beat to the object
  still sounds its refund. Playing them from the local
  `BuyBuildApplied` result is left for the co-op build residual above.
