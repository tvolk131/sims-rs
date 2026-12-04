# Interface sounds: a 1.91 cross-reference audit of `PlaySoundEvent`

*Decided 2026-12-03.*

- **Status:** Accepted (audit; there is no code change in this record)
- **Scope:** Docs only. This record lists work for `crates/sims-game/`
  and `crates/sims-ui/` and does not change them.
- **Prompted by:** the `UI_speed_*` finding. The speed table at
  `0x53b7ea` was never wired in `sims-game`, though `sims-audio` already
  resolves its names. This audit sweeps every interface sound in the
  same way.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture. Port
paths are on `main` at `4b3460f9c`.

## Method

1. **Every call to `PlaySoundEvent` `0x57a54c`.**
   - It is thiscall on `[[0x6e48bc]+0x10]`, `ret 8`, with the arguments
     `(name, object)`. An interface sound passes object −4.
   - There are 145 direct call sites, plus the wrappers in the next
     table.
   - Each site's name argument was resolved, either from the
     `push imm32` string or from the table or field it is loaded from.
2. **Comparison with the port.** Each name and trigger was compared
   with:
   - `Hud::play` (`crates/sims-game/src/hud/pointer.rs:144`), the names
     in `crates/sims-game/src/hud/state.rs`, and the string literals in
     `sims-game` and `sims-ui`;
   - the neighborhood shell's `audio_queue`
     (`crates/sims-game/src/neighborhood/pointer.rs:285`).
3. **Resolution in the install (read-only).**
   - Every Missing or Mismatched name below appears in the install's
     `SoundData/SimsGeneratedHitSource.hot`.
   - `sims-audio` looks names up case-insensitively
     (`crates/sims-audio/src/hot.rs:421`).
   - So each fix in this record needs only the trigger, and no audio
     work. Spelling differences such as `UI_Error`/`UI_error` and
     `Ui_CAC_CycleHead`/`UI_CAC_Cyclehead` resolve to the same event.

### Wrappers around `0x57a54c`

| Wrapper | What it plays | Callers |
| --- | --- | --- |
| `0x579ea2(name)` | the name, object −4 | 24 |
| `0x5e4855(bit)`, the button player | the button's per-event field, or the default, when `[+0x150] & bit` | every `cTSWinBtn` subclass |
| `0x53b7ea(from, to)` | the speed table | 4 (`0x53a2c3`) |
| `0x492a72` | `UI_error`, at most once per 400 ms | 19 |
| `0x492aa3` | `UI_buy_moneyback`, at most once per 400 ms | 8 |
| `0x492ad4` | `UI_moneyback`, at most once per 400 ms | 2 |
| `0x492b05` | `UI_archtool_delete`, at most once per 400 ms | 14 |
| `0x492b36` | `UI_object_rotate`, at most once per 400 ms | 1 (`0x485dd7`) |
| text field `0x5f2530` / `0x5f45c7` | `+0x19c` / `+0x1a8`, both `UI_Error` by default (`0x6d7be0`) | `0x5f298d`, `0x5f29c3`, `0x5f47be` |

Each 400 ms helper compares the clock `[0x6e54e0]` with its own last
time. If less than 400 ms have passed, it does not play.

### The generic button sound (`cTSWinBtn`, vtable `0x673e38`)

Every button class derives from `cTSWinBtn`. Its constructor is
`0x5e3844`, it allocates `0x194` bytes, and it sets the sound mask
`+0x150` to 9 (`0x5e38a9`).

| Event bit | Trigger | Per-button field | Default (global) |
| --- | --- | --- | --- |
| 1 | left press on an enabled button (`0x5e4478`, `+0x168 != 0`) | `+0x184` | `0x6fe988` = `UI_click` |
| 8 | left press on a disabled button (`0x5e4478`) | `+0x18c` | `0x6fe968` = `UI_error` |
| 2 | left release after activation (`0x5e4563`, `+0xf4` ∈ {0, 2}, `+0x169` set) | `+0x188` | `0x6fe978` = none |
| 4 | pointer enters an enabled button (`0x5e46bb`) | `+0x180` | `0x6fe998` = none |

- `0x5e4931(a1, a2, a3, a4)` sets a button's own names: a1 → `+0x180`,
  a2 → `+0x184`, a3 → `+0x188`, a4 → `+0x18c`.
- `0x5e48c5(a1, a2, a3, a4)` sets the defaults. A null a2 restores
  `UI_click` and a null a4 restores `UI_error`.
- So, by default, every enabled button **clicks on press** and every
  disabled button **plays `UI_error` on press**. A key that does a
  button's job presses no button, so it plays neither sound unless its
  own code plays one.

The control panel builds 21 buttons:

- 16 at `0x53822e..0x5384d8` (`+0xd8..+0x114`), which keep mask 9;
- 5 at `0x538cb3..0x538f68`: pause, normal, fast, ultra and help
  (`+0x118..+0x128`, ids 2026, 4705, 4706, 4707 and 4993). Their masks
  are cleared to 0 at `0x538d23`, `0x538dd0`, `0x538e7d`, `0x538f2a`
  and `0x538fd7`, so they never click. The speed buttons play the speed
  table instead.

`cPickFamilyItemMember` (`0x5431e5`) and one Create-a-Sim button
(`0x562c83`) also clear the mask to 0.

The port knows the mask-9 rule in some places:

- `crates/sims-ui/src/help.rs:514`;
- `crates/sims-ui/src/budget.rs:494`;
- `crates/sims-ui/src/credits.rs:451`.

It does not apply the rule to the control panel as a whole. See
[Live HUD](#1-live-hud-and-pie-menu).

## Summary

| Class | Count | Where |
| --- | --- | --- |
| **Wired and verified** | 22 triggers | [the table below](#wired-and-verified) |
| **Missing** | 19 items (L1–L7, B1–B3, O1–O2, N1–N7) | sections 1–5 |
| **Mismatched** | 5 (X1–X4, M7) | sections 1–2 |
| **Out of scope** | 6 groups | [the last section](#out-of-scope-or-dropped) |

## Wired and verified

| Sound | 1.91 | Port |
| --- | --- | --- |
| `UI_click`, select a Sim | `0x4cfa51` (`0x4cf9c4`, on a successful select or re-select) | `crates/sims-game/src/hud/state.rs:23` (`CLICK`) on the portrait press |
| `UI_click`, the walls and roof radio | `0x53a34d` | `crates/sims-game/src/game/commands.rs:326` |
| `UI_click`, a dialog answer | the button's mask-9 press | `crates/sims-game/src/game/commands.rs:358` |
| `UI_click`, the Options tabs, toggles and detail | the button's mask-9 press | `crates/sims-game/src/hud/pointer.rs:907` |
| `UI_click` / `UI_whoosh`, the camera strip | the strip's buttons | `crates/sims-game/src/hud/camera_strip.rs:130-144` |
| `UI_click`, the credits OK button | `0x5e4855` | `crates/sims-game/src/neighborhood/pointer.rs:285` |
| `UI_whoosh`, a help balloon closes or opens | `0x50fb49`, `0x50fbcf` | `Hud::balloon_whoosh` (`crates/sims-game/src/hud/pointer.rs:413`) |
| `UI_whoosh`, the budget dialog opens | `0x53a793` (`0x53a757`) | `crates/sims-game/src/game/budget_dialog.rs:66` |
| `UI_queue_delete` / `UI_error`, a queue icon press | `0x4cb126` | `crates/sims-game/src/game/pointer/pie_menu.rs:316-330` |
| `UI_error`, Home/End walls | `0x4d13e6` | `step_walls` (`crates/sims-game/src/game/commands.rs:1248`) |
| `UI_error`, PageUp/PageDown | `0x4d149e` | `step_floor` (`commands.rs:1274`) |
| `UI_error`, the Tab floor | `0x4d156d` | `toggle_floor` (`commands.rs:1325`) |
| `UI_error`, the House button refused | `0x51be36` | `crates/sims-ui/src/hud/hit.rs` `check_press` → `Command::Refused{error:true}` (`pointer.rs:891`) |
| `UI_error`, special effect auto-centre fails | `0x4d3880` | `crates/sims-game/src/game/special_effect.rs:145` |
| `ui_camera_photo` | `0x4b1679` (`0x4b15d6`) | `special_effect.rs:35` (`SNAPSHOT_SOUND`) |
| `UI_object_move` | `0x48627a` (`cMoveTool` `+0x20`, `0x485f98`) | `crates/sims-game/src/game/pointer/press.rs:286`, `:361`; `coop_shell.rs:1471` |
| `UI_object_move_place` / `UI_error` | `0x486097` (`[0x6e4acc]` test) | `press.rs:256`, `:332`; `coop_shell.rs:1553` |
| `UI_object_place` | `0x486548` (`cMoveTool` `+0x2c`, `0x4864d0`) | `state.rs:36` (`OBJECT_PLACE`) in `buy_mode.rs` |
| `UI_bld_dragtool_mousedown` / `_mouseup` | floor `0x488885`/`0x488ad9`, wallpaper `0x48a27c`/`0x48a59a`, wall `0x48b1cc`/`0x48b585`, pool `0x48f27f`/`0x48f7e4`, water `0x4979f8`/`0x497e99` | `crates/sims-game/src/game/build_mode.rs:1351-1701` |
| `UI_moneyback`, `UI_buy_moneyback`, `UI_archtool_delete` | `0x492ad4`, `0x492aa3`, `0x492b05` | `buy_mode.rs`, `build_mode.rs:1589-1701`. The 400 ms limit is missing; see M7. |
| destination picker `UI_click`/`UI_error` | the picker's mask-9 buttons | `crates/sims-game/src/game/shell_state.rs:648-670` |
| special-panel pickers `UI_click`/`UI_error` | their mask-9 buttons | `crates/sims-game/src/game/special_panels.rs` |

## 1. Live HUD and Pie Menu

### Missing

| # | Sound | 1.91 trigger and caller | Port hook |
| --- | --- | --- | --- |
| L1 | `UI_speed_Pto1`, `Pto2`, `Pto3`, `1toP`, `1to2`, `1to3`, `2toP`, `2to1`, `2to3`, `3toP`, `3to1`, `3to2` (12 names) | Described in [The speed table](#the-speed-table-0x53b7ea). | `Game::set_speed` (`crates/sims-game/src/game/ticking.rs:289`), the one funnel for `Command::SetSpeed` / `TogglePause` (`commands.rs:~261-265`) and `LotHotkey::TogglePause`. |
| L2 | `UI_queued`, after a pie pick | `0x4d2cb7`, called at `0x48de12` in the pick routine `0x48dd67` once `0x45d20b` accepts the entry: it stores the pick at `+0x1194..+0x11a4` and plays. | `order` (`crates/sims-game/src/game/pointer/pie_menu.rs:251`), on success. Deferred by `20261201-live-mode-pie-autonomy-queue-parity.md:210`. |
| L3 | `UI_queued`, a queue icon appears | `0x4d2cfd` (from `0x4d2aae`): a new icon is added while fewer than 4 are queued, and plays through `0x579ea2` at `0x4d2d9c`. | The place where the queue view gains an icon (`sims_ui::queue::Queue`, drained in `Game`). It can sound in the same frame as L2; play both, as 1.91 does. |
| L4 | `UI_error`, a failed pie pick | `0x48de48` (`0x492a72`, 400 ms limited) on the failure branch `0x48de33` of `0x48dd67`: the entry has no object, or `0x45d20b` refuses it. | `order` (`pie_menu.rs:251`), on refusal. Deferred by `20261201-live-mode-pie-autonomy-queue-parity.md:211`. |
| L5 | `UI_piemenu_appear`, `UI_piemenu_highlight`, `UI_piemenu_select` | `0x5eba1b` (appear), `0x5eb598` (highlight changes), `0x5eb426` (select). Gated by `+0x17c`, which is 1 from `0x5ea380`. | Named in `crates/sims-ui/src/pie.rs:90-92` (`SOUNDS`) but never played. Hooks: `open_menu` (`pie_menu.rs:47`), the hover update, and `order`. |
| L6 | `UI_click`, every enabled control panel button except speed, pause and help | 16 buttons at `+0xd8..+0x114` with mask 9, played through `0x5e4855` on press. | `Hud::press` (`crates/sims-game/src/hud/pointer.rs`): play `CLICK` for every press that lands on an enabled button. Today it plays only for `OpenOptionsTab`, `ToggleOption` and `SetDetail` (`:907`). This covers the mode buttons, the panel buttons (Needs, Relationships, Job, Personality, House…), rotate, zoom, floor, walls and the camera. |
| L7 | `UI_whoosh`, the Buy/Build catalog popup appears | `0x5083e3` in `0x508387` (`cWinCatalogPopup`), only when the popup was not already shown (vtable `+0x38` false). Callers: `0x500fdf`, `0x501177`, `0x5063a5`, `0x506686`, `0x529c5e`, `0x529f2b`. | Where the buy or build panel first shows its popup card (`crates/sims-ui/src/buy/panel_layout.rs:44`). Not played anywhere today. |

### Mismatched

| # | What | 1.91 | Port today | Fix |
| --- | --- | --- | --- | --- |
| X1 | A press on a disabled mode button | `0x5e4478`: a disabled button plays event 8, `UI_error`. | `crates/sims-game/src/hud/pointer.rs:871-879` drops the press with "nothing, and no sound". | Play `ERROR` in that arm (both the `SetMode` arm and the `TogglePanel`/`BuyToggleSort` arm). |
| X2 | The panel collapse/expand | `0x4cfc75(state, force)` plays `UI_whoosh` (`0x4cfca6`) only when the state changes, `force == 0` and the panel **expands**. The collapse button itself clicks (mask 9). F1, F2 and Space press no button, so they play no click. | `toggle_panel` (`commands.rs:869`) always plays `CLICK` at `:892`, with no expand whoosh. | Play `WHOOSH` on an un-forced expand. Play `CLICK` only from the button press (L6), not from the key paths. |
| X3 | The F2 sort toggle in an expanded Buy panel | `0x4d181f` → `0x4cf3af` → `0x4cf3da`, which calls nothing, so there is no sound. | `hotkey_mode` plays `CLICK` (`commands.rs:982`). | Drop that `CLICK`. The sort button's own press clicks through L6. |
| X4 | F1 closing the camera strip | No sound call was found on the F1 path (`0x4d1826..0x4d1869`). It calls `0x4cea2f`, `0x416920`, `0x4cfc6e` and `0x4cfc75`, and only the last can sound (the expand whoosh). | `hotkey_mode` plays `CLICK` (`commands.rs:958`). | Verify. If the strip close is a vtable call this sweep could not follow, keep the click; otherwise drop it. |

### The speed table (`0x53b7ea`)

`0x53b7ea(from, to)` is thiscall, `ret 8`.

- It maps each speed to a class: 0 → P; 760 (`0x4425a2`) → 1;
  924 (`0x46d264`) → 2; 994 (`0x46d26a`) → 3.
- An unknown `from` counts as 1 and an unknown `to` counts as 3.
- It plays the entry at index `from·4 + to` of the 16-entry table
  `[—, Pto1, Pto2, Pto3, 1toP, —, 1to2, 1to3, 2toP, 2to1, —, 2to3, 3toP, 3to1, 3to2, —]`
  (strings at `0x6cd3a8..0x6cd458`), with object −4. The `—` entries
  are null and play nothing.

Its callers are all in the control panel handler `0x53a2c3`:

| Button | Site | Arguments |
| --- | --- | --- |
| pause (`+0x118`) | `0x53a56b` → `0x53a5a2` | paused: `(P, current)` (current = `[+0x44]` via `0x4b4513`); not paused: `(current, P)` |
| speed 1 (`+0x11c`) | `0x53a615` | `(paused ? P : current, 1)` |
| speed 2 (`+0x120`) | `0x53a698` | `(paused ? P : current, 2)` |
| speed 3 (`+0x124`) | `0x53a713`, then `0x53a748` | `(paused ? P : current, 3)`, then a second call `(current, 3)` |

The second speed-3 call is a 1.91 quirk. When the game was not
paused, both calls pass the same pair. Port it as two plays; when
`from == to` the entry is null and nothing plays.

The hotkeys `` ` ``, `p`/`P` and `1`/`2`/`3` reach the same handler.
`0x53b92b(n)` sends the button's command (vtable `+0x12c`) for
`+0x118..+0x124`, so **the keys play the speed sounds too**.

Hooking `Game::set_speed` covers clicks, keys and co-op echoes alike.
Co-op should play only for the local player's own change, as the other
HUD sounds do.

The speed and pause buttons have mask 0, so they never `UI_click`
(see L6).

## 2. Buy and Build tools

### Missing

| # | Sound | 1.91 trigger and caller | Port hook |
| --- | --- | --- | --- |
| B1 | `UI_object_rotate` | `0x492b36` (400 ms limited) from `0x485dd7` in `cMoveTool` `+0x1c` (`0x485a2e`). It plays when the held object's facing changes from the pointer (`0x485d98..0x485dd7`). | `rotate_held` (`crates/sims-game/src/game/buy_mode.rs:809`) and the pointer-driven facing update in the move path (`crates/sims-game/src/game/pointer/press.rs`). The 1.91 site is the pointer path; also check whether the key rotate (`0x486cb8`) passes it. |
| B2 | `Ui_terrain_level` | `0x485050` in `cLevelDirtTool` `+0x2c` (`0x484f2d`), after the level commit (signal 0x85 via `0x40760d`). | The terrain-level release in `build_mode.rs` (`BuildDrag::Terrain`, `:1662-1669`). |
| B3 | `Ui_terrain_raise` / `Ui_terrain_lower` | `0x491f79` in `0x491d47`: raise when `[esi+0x54] > 0`, else lower. | The raise/lower step in `build_mode.rs` (`current_terrain_mode` `:512-532`, the drag at `:1474`). The port plays only the generic drag sounds there today. |

Two build sites are not tied to a class name. These two functions are
not vtable slots, so no class was found for them:

- `0x48a172` (drag down `0x48a27c` and `UI_error` `0x48a2c8`) is wired;
- `0x491d47` (B3) is missing.

### Mismatched

| # | What | 1.91 | Port today |
| --- | --- | --- | --- |
| M7 | The 400 ms limit | `0x492a72`, `0x492aa3`, `0x492ad4`, `0x492b05` and `0x492b36` skip a play within 400 ms of their own last play (clock `[0x6e54e0]`). | `Hud::play` has no limit, so a fast drag or repeated refusal plays every time. Add one last-play time per limited name in `Hud`, on the interface clock. |

## 3. Camera, Floor, Wall, Zoom and Rotate controls

The 1.91 key paths for these play only the errors already wired:
`0x4d13e6`, `0x4d149e` and `0x4d156d`.

Their panel buttons are among the 16 mask-9 buttons, so a press
clicks, and a press on a disabled one plays `UI_error`. The port plays
neither. Both are covered by **L6** and **X1** in section 1; there is
no separate hook.

| # | What | 1.91 | Port today | Fix |
| --- | --- | --- | --- | --- |
| C1 | Rotate, zoom, floor up/down, walls up/down/cutaway and roof **buttons** | `UI_click` on press (mask 9) | The walls and roof radio click (`commands.rs:326`). Rotate, zoom and floor are silent. | L6 |
| C2 | The same **keys** (`<`/`>`, `+`/`-`, PageUp/PageDown, Home/End) | No click | No click | Already matches. Keep it so when L6 lands. |

## 4. Options, Dialogs and Help

### Missing

| # | Sound | 1.91 trigger and caller | Port hook |
| --- | --- | --- | --- |
| O1 | `UI_Error`, a text field refuses a character | `0x5f298d`: if `0x5f4bfa` refuses the character, play `+0x1a8`. Otherwise, if the insert (`0x5f32bc` / `0x5f347b`) fails (a full field), play `+0x19c`. | The text fields in the port: edit bio (`crates/sims-ui/src/edit_bio.rs`), lot and family names, and CAS names. |
| O2 | `UI_Error`, a paste does not fit | `0x5f47be`: the paste insert fails, play `+0x19c`. | Same fields, on paste. |

The help, budget and credits dialogs already follow the mask-9 rule
(`help.rs:514`, `budget.rs:494`, `credits.rs:451`). The Options toggles
click (`pointer.rs:907`). The Options action buttons (Save,
Neighborhood, Quit, Reset Tutorial) capture on press and act on
release. Under mask 9 their **press** clicks; check that this path
(`pointer.rs:897-903`, which returns before `:907`) plays `CLICK` on the
press.

## 5. Neighborhood, Family Bin and CAF

None of these is played in the port today. `sims-game`'s neighborhood
shell queues only music and the credits click.

| # | Sound | 1.91 trigger and caller | Port hook |
| --- | --- | --- | --- |
| N1 | `UI_Nhood_click` as **the default** click | Six screens call `0x5e48c5` with `UI_Nhood_click` in the click slot on entry (`0x54a237`, `0x55170b`, `0x5569a2`, `0x55e901`, `0x564a0d`, `0x568b87`), and reset to `UI_click` on leaving (`0x54aeb5`, `0x55225f`, `0x557d88`, `0x55f619`, `0x5653bb`, `0x5698bb`). So every mask-9 button on those screens clicks `UI_Nhood_click`. | One "default click" field on the neighborhood shell, used for every enabled button press there. Check the credits OK button (`neighborhood/pointer.rs:285`, today `UI_click`): if the credits open from one of these screens, they inherit `UI_Nhood_click`. |
| N2 | `UI_Nhood_click`, per button | `0x5e4931` with `UI_Nhood_click` at `0x54aaf7`, `0x54d1a1`, `0x551d72`, `0x55564e`, `0x557580`, `0x55daea`, `0x55f0db`, `0x564fc9`, `0x567545`, `0x5694cf`, `0x56c2a7` | The same press path |
| N3 | `UI_Nhood_rollover` | `0x54f16b` gives a button `UI_Nhood_rollover` (bit 4) and `UI_Nhood_click`, mask 5 (`0x54f170`): enter plays rollover, press plays click, and a disabled press is silent. | The neighborhood hover update (enter edge only) |
| N4 | `UI_Nhood_bdoze`, `UI_Nhood_bdoze_cancel`, `UI_Nhood_bdoze_demolish`, `UI_Nhood_bdoze_evict` | Direct `0x57a54c`, object −4, at `0x54b5c6`, `0x54b96b`, `0x54c221`, `0x55268d`, `0x552d1b`, `0x553ccc`, `0x55452a`, `0x5584da`, `0x558fc4`, `0x55b2ab`, `0x55fe26`, `0x560644`, `0x5617a5`, `0x5657f0`, `0x565cea`, `0x56653f`, `0x569fec`, `0x56a69f`, `0x56b19e`: bulldoze armed, cancelled, a lot demolished, a family evicted. | The neighborhood bulldoze and evict commands (`crates/sims-game/src/neighborhood/commands.rs`, `lots_and_families.rs`). Map each site to its branch when wiring. |
| N5 | `UI_CAC_CycleParts` / `UI_CAC_Cyclehead` | The CAS arrows: `+0x148`/`+0x14c` get `UI_CAC_CycleParts` and `+0x150`/`+0x154` get `UI_CAC_Cyclehead` (`0x54640f..0x546448`), as the arrows' click names. | The Create-a-Sim arrow presses |
| N6 | `UI_CAC_personpts` / `UI_nhood_error` | `0x56324b` (via `0x579ea2`, in `0x563221`): a personality point changes, or `UI_nhood_error` at the limit (`0x563246`) | The CAS personality bar press |
| N7 | `UI_NHood_error`, a text field's full-field error | `0x546636`, `0x546783`, `0x548894`, `0x5488aa` store it into a text field's `+0x19c` (see O1) | The CAS and family name fields |
| N8 | The family bin member buttons are silent | `cPickFamilyItemMember` clears its mask to 0 (`0x5431e5`) | Keep them silent when N1 lands. |

## 6. Travel and Exits

No interface sound is specific to travel. The direct sites near
travel and the neighborhood screens play music, ambience or background
events (for example `0x4ce44f`, `0x549f2a`, `0x54b76c`, `0x551412`, and
`0x4412d1` with its fade and the stop of all object sounds). The port
covers these through music modes:

- `crates/sims-audio/src/music.rs`;
- `crates/sims-audio/src/player/music_modes.rs`;
- `crates/sims-game/src/neighborhood/travel_shell.rs`;
- `crates/sims-game/src/neighborhood/rezone_and_import.rs`;
- `crates/sims-game/src/sound/lot.rs`.

They are outside this audit. Travel and exit buttons are ordinary
mask-9 buttons, so they are covered by L6 and, on neighborhood screens,
N1. The destination picker is already wired.

## Out of scope or dropped

| What | 1.91 | Why |
| --- | --- | --- |
| VM primitive sounds | `0x452abd` | Object sounds from the VM, not interface sounds; already ported in `sims-vm`. |
| Route sounds | `0x45b3a0`, `0x45b989` | Same |
| A person's sting | `0x4a6a5b` | Already ported (#751). |
| Footsteps | `0x59175e` | Already ported (`sims-people` / `sims-audio`). |
| Music, ambience and the expansion lot events | the sites in section 6 and the `0x579ea2` callers that pass them | Music modes, not interface sounds; covered elsewhere. |
| `UI_error` for the Free Will toggle on a lot that forbids it | `0x5163bc` | Unreachable: the checkbox is hidden on those lots (`crates/sims-ui/src/options/state.rs:51-52`). |
| An unidentified site | `0x4f842b` | It takes names from locals with object −2 or `ebx`, and is not an interface sound. Left for the VM audit. |

## Suggested batches for Track B

1. **Speed and pause** (L1): one hook in `Game::set_speed`, plus the
   speed-3 double play. Test: a click and a key give the same sound
   sequence.
2. **Generic button sounds** (L6, X1, X2, X3, X4, C1): one rule in
   `Hud::press`, where an enabled hit clicks and a disabled hit errors,
   with the speed, pause and help buttons excluded. Then remove the ad
   hoc `CLICK`s that keys play.
3. **Pie and queue** (L2–L5).
4. **Build and buy tools** (B1–B3, M7).
5. **Text fields** (O1, O2, N7).
6. **Neighborhood and Create-a-Sim** (N1–N8).

Ratchet impact: each batch adds interface sound events, so a scene that
presses a control panel button or changes speed gains audio events. The
picture is unchanged.
