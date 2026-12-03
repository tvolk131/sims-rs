# sims-game: the HUD's language, the next-Sim tests, and the keys an open pie takes

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only (not `tests/ratchet.txt`).
- **Amends:** the host follow-ups and Residuals of
  - `20261202-formats-slot-v5-and-ui-hud-language.md` (#721: "The host's
    language"),
  - `20261202-sims-game-host-191-followups.md` (#716: "Co-op Space and the
    selection outside the roster", "The pie's Space click", "Other lot
    hotkeys with a pie open", "Keys taken elsewhere"),
  - `20261202-live-pie-menu-keyboard-and-shift-parity.md` (whether the
    modal loop delivers every key to the menu window).

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. The ratchet's
28 scenes are byte-identical and `ratchet.txt` is unchanged: the host
still draws in US English, and no scene presses a key with a pie open.

All addresses are Complete Collection 1.91, read from the image at base
0x400000 (disassembly only; no new live capture).

| Item | Where | 1.91 | Result |
| --- | --- | --- | --- |
| The HUD's language reaches the draw | `hud/draw.rs`, `Hud::language` | `[[0x6e48bc]+0x64]`, 0x5213aa | **Fixed** |
| Co-op Space | test only | 0x48de94..0x48dec8 | **Tested** |
| Space and `n` with an outsider selected | test only | 0x445677 | **Tested** |
| Lot keys with a pie open | `app/input.rs` `App::key`, `pie_has_the_keyboard` | 0x5dab4b, 0x5d6f87..0x5d6ffe, 0x5da97f..0x5da99c, 0x5eb332, 0x5eb2de | **Fixed** (the pie takes every key) |
| Key up with a pie open | `App::release_lot_key` | 0x4d18aa not reached | **Fixed** |
| Ctrl+Shift+C with a pie open | `cheat_toggle_allowed` | 0x5d7ac3, reached through 0x4d18a0 | **Fixed** |
| The pie's Space click | `Game::cycle_next_sim` | 0x51ba5d, 0x51ba62..0x51bae0, 0x48dc0d, 0x48dce2, 0x4cfa51 | **Fixed** (no click) |

## Decision 1: the host hands its language to the draw

`Hud::draw_for_lot_at_with_selection` sets `controls.language` from
`Hud::language` on every draw, beside the camera and speed, before any
`sims_ui::hud::draw_with_thumbnails` call. `sims-ui` draws the
personality rows with it (`personality_lift`, 0x5213aa, #721). The byte
is still US English, the only language the port loads, so nothing draws
differently.

Test (`game/tests/language_and_next_sim.rs`):
`the_hud_draws_the_panel_in_its_language` sets the byte through a
test-only `Hud::set_language`: 0x13 changes the Personality frame and
`controls.language`, 0x12 and US English draw the same frame. Without the
line in `draw.rs` the 0x13 case fails.

## Decision 2: co-op Space and the outsider (tests)

#716 left both untested. Both run on the open pack:

- `coop_space_centres_once_its_selection_applies`: a host on a memory
  mesh. With a follow of the first Sim on, Space sends `SelectPerson` and
  neither moves the view nor ends the follow. Once the batch runs, the
  next Sim is selected, the follow ends and the view centres
  (`Game::resolve_space_centre`). No click. A mode change before the
  batch forgets the centring, and the selection still applies.
- `space_and_n_leave_an_outsider_selected`: the household's family
  (global 9's) loses the selected Sim, so a resident is no longer
  selected (0x445501 finds no index, 0x445677). Space, `n` and the pie's
  Space (`cycle_next_sim`) select nobody, move nothing, note nothing and
  play nothing. With a pie open, its Space still closes the pie and
  presses again, so the pie opens again at the same place for the same
  Sim.

## Decision 3: an open pie has the keyboard (Fixed)

#716 and the pie-keyboard ADR left this open: is every key delivered to
the pie window, or do accelerators and lot hotkeys get through?

**The modal loop** (`0x5dab4b`) makes the pie the window manager's key
window (`[mgr+0x24]`, 0x5dac19). It pumps Windows messages itself
(0x5dac26..0x5dac70: peek, translate, dispatch, through import thunks
the image does not name), with no accelerator table.

**The window procedure** passes key down, key up and character messages
to the manager (0x5d6f87..0x5d6fe9). If the manager returns false they go
to the default window procedure (0x5d6ff6..0x5d6ffe), not to another
window. The manager hands keyboard kinds 4 to 6 to the key window only
(0x5da97f..0x5da99c, the window's `DoMessage`, 0x5dc9a9: kind 4 →
`+0xd8` `OnChar`, 5 → `+0xdc` `OnKeyDown`, 6 → `+0xe0` `OnKeyUp`).

**The pie** (`cTSPieMenu`, vtable 0x674b54):

- `OnKeyDown` (0x5eb332) sends the key to its owner, the Live panel, as
  message 0x12 (Escape as 0x10). It returns false and does not pass the
  key to a parent. The panel (0x51b7f6 → 0x51ba1c) answers Tab, Escape
  and Space, broadcasts 0xd8 for codes 0x5a and 0x7a (`Z` and F11 as
  virtual-key codes; unported, as before), and swallows the rest
  (0x51c4b0).
- `OnChar` (0x5eb2de) sends the character to the owner as 0x11, which
  the panel ignores. It then passes it to its parent, the root window the
  modal loop added it to (0x5dabe2 → 0x5dc33c, whose call of the child's
  `vf+0x1c`, 0x5dc2aa, sets `[+0x40]`). The root's
  `OnChar` is the base window's (0x5dd809), which has no parent to pass to.
- `OnKeyUp` is the base window's (0x5dd841): the parent again, the root,
  whose `OnKeyUp` is also the base window's.

So the lot window's handlers never run while a pie is open: `OnKeyDown`
(0x4d12b1: F1 to F5 at 0x4d1639.., Tab, Enter, Escape, PgUp/PgDn,
Home/End, the arrows), `OnChar` (0x4d0ef0: the Live tool's keys,
0x48de56, and the lot's character keys) and `OnKeyUp` (0x4d18aa). The
root window's `OnKeyDown` (0x5d7ac3, which opens the cheat console on
Ctrl+Shift+C) runs only when the lot's `OnKeyDown` passes a key on
(0x4d18a0 → 0x5dd823), so it does not run either.

**In the port:**

- `pie_has_the_keyboard(game)` is `game.menu().is_some()`. `App::key`
  gives Tab and Space to `Game::pie_key` (no repeats, as before) and then
  returns for **every** key, so no `LotHotkey` runs with a pie open.
  Port-only bindings (Ctrl+S, Ctrl+L, Ctrl+T, Ctrl+H, F7, F8, F9) stop
  there too. Escape still reaches the pie through `Game::escape_lot`.
  F6 / Ctrl+M (the co-op lobby, port-only) is decided before `App::key`
  and is unchanged.
- `App::count_lot_key` counts nothing then (unchanged).
  `App::release_lot_key`, the key up path, now leaves `[lot+0x170]` alone
  too. So a key held from before the pie opened and let go during it does
  not reset the count. Losing the focus and a new lot still reset it.
- `KeyboardFocus::pie_open` keeps Ctrl+Shift+C from opening the cheat
  console. An open console still closes with it: the port gives the
  console the keys before the pie.

Test (`app/tests/hotkeys.rs`):
`an_open_pie_keeps_every_other_key_from_the_lot` opens a pie through the
app and presses F2, F3, F4, F5, F10, Left, PgUp, Enter, `3`, `p`, the
backquote, `+`, `,` and `n`. Each leaves the pie open, counts nothing,
and changes no mode, speed, pause, camera, selection or camera strip. A
key up leaves the count at 1, and the cheat toggle is refused. Once the
pie closes, a key up resets the count and F2 goes to Buy. The earlier
`an_open_pie_takes_tab_and_space_before_the_lot_hotkeys` and
`n_selects_the_next_sim_and_only_a_first_key_down_does` pass unchanged.

## Decision 4: the pie's Space plays no click (Fixed)

Past 0x51ba62 the pie's Space answers −2 to the visible menu (vf+0x268,
0x5eb762). That posts message 0x10 and ends the modal loop. The picker
then takes −2 (0x48dc0d): it closes a submenu head (0x587cb0) and the pie
(0x48dce2: 0x587c97, hide 0x5de0d0, 0x48e2b0), and runs the press again
(0x48d09e..0x48d103 → the tool's `vf+0x1c`, then 0x48cc2e). None of these
calls the sound player (0x579ea2). Neither does 0x445501, which selects
through 0x445449 and posts signal 0xe4.

`UI_click` (string 0x6c7b64) is played at only two places:

- 0x4cfa51, in the click's select 0x4cf9c4. It is called from 0x4cf9ab,
  the lot's press on a household Sim (0x4d4ddf), and from 0x51bd7e, the
  panel's message 1, a portrait click.
- 0x5e48ef, a button gadget's default press sound.

The port's pie Space selected through `Game::select`, a click's select,
and played `UI_click` for another Sim. `Game::cycle_next_sim` now selects
through `Game::step_next_sim` (0x445501), as the Live tool's Space does.
That select is the same, the click aside: in co-op the command is sent,
the sign is written, and a refusal leaves a note. A refused select still
returns the Sim chosen, so the waiting press behaves as before.

The click's select also centres on a Sim who shares the selected Sim's
neighbour (GUID) instead of selecting them (0x4cfa0d..0x4cfa47). The
pie's Space does not do that any more. 0x445449 compares the person
object it is given with the selected one (0x445460, `cmp eax, [ebp+8]`),
not their neighbours. `step_next_sim` compares object IDs, so it does the
same.

Test: `the_pie_space_selects_the_next_sim_without_a_click`.

## Residuals

- **Z and F11 with a pie open** (0x40760d(0xd8, 0)) stay unported. Signal
  0xd8's listeners were not read.
- **Repeats.** The pie gets a held key's repeats in 1.91 (0x5eb332 sees
  every key down), and the port still uses a held Tab or Space once.
  Unchanged.
- **Signal 0xe4's handlers** (0x4f65dd and on) were checked only for a
  direct `UI_click`: none passes 0x6c7b64 to 0x579ea2. A sound they play
  some other way was not looked for.
- **The language** is still always US English: only a loaded language
  other than US English would change the frame.

## Roadmap

- **Closed:** the host's language (#721); co-op Space and the outsider
  tests (#716); lot keys, key ups and the cheat toggle with a pie open;
  the pie's Space click.
- **Next:** nothing new on the host side. `sims-ui`'s other
  language-dependent pieces (`JobLayout::for_language`) are #721's.

## Verification

- `cargo fmt --all -- --check`; `cargo clippy --release --workspace
  --all-targets -- -D warnings`.
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p sims-game`, public
  and `--document-private-items`: 0 warnings.
- `cargo test --release -p sims-game`, with `SIMS_INSTALL` unset, and
  with `SIMS_INSTALL` and `SIMS_RATCHET` set: 28/28 `ratchet: ok`,
  `ratchet.txt` untouched.
- `python3 scripts/check_repository.py --history HEAD`: 0 violations.
