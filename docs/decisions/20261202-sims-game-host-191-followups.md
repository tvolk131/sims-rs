# sims-game host follow-ups of the 1.91 HUD residuals

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only (not `tests/ratchet.txt`).
- **Amends:** the host follow-ups and Residuals of
  - `20261202-sims-ui-191-final-residuals.md` (#708: `pointer_down`, the
    pet view, the language, selection follow),
  - `20261202-game-and-viewer-191-residuals.md` (#707: the Live tool's
    space, `n` and `N`, `[lot+0x170]`, the second switch's `q s t v`),
  - `20261202-vm-and-game-191-cross-crate-followups.md` (#700: selection
    follow).
- **Corrects:** #708's Decision 5 reading that the panel follows the
  selection only on flag 8 (Decision 4 here).

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
`crates/sims-game/tests/ratchet.txt` is unchanged, and every scene's
`ratchet:` line is byte-identical to main's.

All addresses are Complete Collection 1.91, read from the image at base
0x400000.

| Item | Where | 1.91 | Result |
| --- | --- | --- | --- |
| Held button on the panel's labels | `game/pointer/press.rs`, `release.rs` | 0x5e4478, 0x5d9a03, 0x5e4563, 0x5e3b40 | **Fixed** |
| Pet picture size | `game/special_panels.rs` `pet_choice_view`, `game/shop_dialog.rs` | 0x521e41..0x521f7d | **Fixed** (246×193) |
| The HUD's language | `hud/state.rs`, `Hud::language` | `[[0x6e48bc]+0x64]`, 0x5213aa | Host side done; `sims-ui` draw Kept |
| Selection follow | `Controls::follow` every pass (unchanged) | 0x4ce390, 0x4732de, 0x473311, 0x51ce79, 0x51d082, 0x51d375, signal 0xe4 (0x4454e6, 0x4f6805, 0x4ce9bf) | **Verified** (no change; #708's flag-8 reading corrected) |
| Re-click centring | `Game::select`, `Game::end_follow_and_centre` | 0x4cfa0d..0x4cfa47, 0x434ced(1) | Verified (already ported), shared with Space |
| `[lot+0x170]` | `app/input.rs` `KeyDowns`, `App::count_lot_key` | 0x4d12e1, 0x4d18b8 (vtable 0x668e4c), 0x4cff21 | **Found and ported** |
| Next Sim from outside the household | `Game::next_resident` | 0x445677 | **Fixed** (selects nobody) |
| Space | `Game::select_next_sim` | 0x48de94..0x48dec8 | **Fixed** (gate, centring, no click) |
| `n`, `N` | `Game::select_next_sim_in_place` | 0x48de7f..0x48de8d | **Fixed** (bound) |
| `q s t v` | — | 0x4d1014, 0x4d1194, 0x4d117a, 0x4d104b | Audited, not ported |

## Decision 1: the held button reaches the panel's labels (Fixed)

A left button down anywhere in the window goes through 0x5e4478, which
takes the mouse (0x5d9a03); 0x5e4563 lets it go on the button up. While
it is held, 0x5e3b40 draws a 4-state text gadget pressed (cyan) when the
button went down on it and the pointer is over it, and plain when it went
down elsewhere. `sims-ui` models that with `Controls::pointer_down` (#708).

The host now sets `pointer_down` to the press point in `Game::press`
(after the travel splash, which takes the press itself) and clears it in
`Game::release`, `Game::release_outside` and the background-capture
release. A lost focus with the button held already goes through
`release_outside` (`app/input.rs` `handle_focus_change`). A release that
lets the button go asks for a redraw even when it does nothing else, so a
label drawn pressed draws again. `Hud::forget` (a restore or a lot's
entry) drops a button held across it: its release goes with the old lot.

The ratchet's `set_panel`, `set_strip` and `open_pie` steps press without
releasing, so `pointer_down` stays set in those scenes. No personality,
zodiac or house label is under those points, and a label the pointer is
not over draws the same whatever the button does, so the scenes are
unchanged (checked: 28/28 byte-identical).

## Decision 2: the pet picture is made at the view's size (Fixed)

The pet dialog's view fills its area between the arrows
(0x521e41..0x521f7d): 246 by 193 in a 300-wide window with a 20-pixel
title line. `shop_preview_params` now takes the size from
`ShopPickerDialog::layout(..).preview_pane` on the current canvas, and
falls back to `CHOICE_VIEW` (200 by 300) only when there is no snapshot
or no pane. Clothing and charms keep 200 by 300 (0x509779).

`sims-ui` measures the dialog's text on its first draw, while native lays
the dialog out when it makes it (0x521b2a..0x521d0c). A picture made
before that draw takes the default measures. When the first draw's
measured view is another size, the host makes the picture again at the
measured size (`remake_pet_picture_at_measured_view`), and the next frame
shows it.

## Decision 3: the HUD's language is US English (host side)

`Hud` keeps the game's language byte (`[[0x6e48bc]+0x64]`), US English,
the only language the port loads, behind `Hud::language`. Behaviour and
the ratchet do not change. `sims-ui`'s `draw_personality` call
(`hud/draw.rs`) still passes `US_ENGLISH` itself, because neither
`Snapshot` nor `Controls` carries a language, and `sims-ui` was out of
scope here. **Kept** until `sims-ui` takes the language from the host.

## Decision 4: the panel follows the selection every pass (Verified, no change)

#708's Decision 5 read the panel's follow as running only on a pass with
the notifier's flag 8 pending. This wave first ported that reading, then
reverted it: 1.91 follows on any pass with any flag, and its timers raise
flags on their own.

**The notifier's pass.** 0x4ce390 runs the update whenever any flag is
pending at `[notifier+0xc]`, not just flag 8. Two timers at `+0x200` and
`+0x210` (0x4732de, 0x473311) raise flag 1 and flags 0x6078000 on their
own, so a pass with some flag comes round all the time. The pass's tail
(0x4ce3f6..0x4ce40c) calls the live panel's update through 0x50a8ec and
resets the flags to `[+0x10]` (0, 0x4ce154).

**The live panel's update** (0x51ce79) reads the notifier's kept
selection (`[+0x1ec]`, 0x4cf9a4):

- `-1` (nobody): it closes the panel (0x51d375 with 0).
- someone, and no panel open (`[+0xfc] == 0`): it opens Needs
  (0x51d082..0x51d095). It checks no flag.
- otherwise it keeps the open panel, following the person's class.

**The kept selection is always the live one.** Every real selection
change posts signal 0xe4 (0x445449 → 0x4454e6, or 0x4454f6 with 0). Its
handler (0x4f65dd → 0x4f66cb → 0x4f67ff → 0x4f68b2) raises flag 8
(0x4ceceb) and runs 0x4ce41b → 0x4ce81c, which keeps the live selection
(0x4ce9bf). A click that selects someone else keeps it too (0x4cf9fe).
So the next Sim (0x445501), deselection and a script's select (0x4513f7 →
0x445449) reach the panel at once, not only clicks.

**In the port:** `Controls::follow`, called on every pass with the live
selection, is that model already: a closed panel opens Needs again on the
next pass while a Sim stays selected, and nobody selected closes it. No
code changed. The test
`a_closed_panel_opens_needs_again_on_the_next_pass` pins it.

The re-click centring (0x4cfa0d..0x4cfa47: end the follow unless the Sim
is the followed one, 0x51ea7a, then 0x434ced with 1) was already ported
in `Game::select`. It now shares `Game::end_follow_and_centre` with
Space.

## Decision 5: the Live tool's Space, `n` and `N` (Fixed)

`[lot+0x170]` counts keys down since a key was last let go. The lot
window's `OnKeyDown` (0x4d12b1, vtable 0x668e4c) adds one for every key
down, repeats too (0x4d12e1). Its `OnKeyUp` (0x4d18aa) sets it to 0 for
any key up (0x4d18b8). #707 had found only the constructor's zero
(0x4cff21).

`OnChar` (0x4d0ef0) passes the character and that count to the cursor
tool. The Live tool's handler is 0x48de56 (vtable 0x667f1c `+0x50`):

- **Space** (0x48de94): when the count is 1, the next Sim (0x445501).
  When there is one, it ends the follow if that Sim is not the followed
  one (0x51ea7a), then centres on it (0x434ced with 1). No click.
- **`N` (0x4e) and `n` (0x6e)** (0x48de7f): when the count is 1, the next
  Sim only.
- It returns true for all three whatever the count. `a`, `s`, `x` and
  `z` return false (0x48de7b), so they reach the lot's second switch.

**In the port:**

- `App` keeps a `KeyDowns` count. `App::count_lot_key` adds one for every
  non-synthetic key press that reaches the lot, repeats too. Keys a
  dialog, text field or overlay takes are not counted, and neither are
  keys while a pie menu is open, which has the keyboard (0x51ba1c). Any
  key release sets the count to 0. So does a new lot (the constructor,
  0x4cff21) and losing the focus (a port guard: the window sees no key
  up then).
- With a pie open, Space is the pie's, as before, and `n` does nothing:
  it neither closes the pie nor changes the Sim.
- `LotHotkey::NextSim` (Space) and the new `LotHotkey::NextSimInPlace`
  (`n`, `N`) act only when the count is 1, with no repeat check of their
  own. So Shift+`N` (count 2) and a held key's repeats do nothing, but a
  held Space's repeat after another key was let go acts, as in 1.91.
- `Game::select_next_sim` now selects through `Game::step_next_sim`
  (0x445501: no click). It then ends the follow and centres. A select the
  lot refuses shows the note and leaves the view alone. In co-op the
  select is a lockstep command: the view moves once the local player's
  `SelectPerson` has run and that Sim is selected
  (`Game::resolve_space_centre`), not when the key is pressed.
  `Game::select_next_sim_in_place` does not centre.
- With someone outside the household selected, 0x445501 finds no index
  (0x445677) and selects nobody. `Game::next_resident` returns `None`
  then, so Space, `n` and the pie's Space leave the selection alone. With
  nobody selected they select the first resident.
- The open pie's Space (0x51ba53..0x51ba5d → 0x445501) keeps its
  behaviour, click included (`Game::cycle_next_sim`).

## Decision 6: the second switch's `q s t v` (Audited, not ported)

After the cursor tool declines a character, 0x4d0ef0's second switch
takes `q s t v`, lowercase only, besides `, < . >`:

- `q` (0x4d1014): calls virtual `+0x28` of the object at
  `[[lot+0x108]+0x48]`.
- `s` (0x4d1194): toggles the byte at 0x6f0188, then calls virtual
  `+0x48` of `[[0x6e48bc]+4]`.
- `t` (0x4d117a): 0x4d3695 with the negation of 0x4d367e's result, a
  toggle of `[lot+0x19c]`.
- `v` (0x4d104b): builds a strings message (0x6c7c2c) and shows it.

The port binds none of them, and none of them collides with a port
binding (`s` with Ctrl is the port's quick save, which 0x4d0ef0 never
sees as a character). Their effects were not read further, so they stay
unported.

## Tests

Install-free and synthetic: the open pack only.

`src/game/tests/host_191_followups.rs`:

- `a_held_button_draws_the_label_under_it_pressed`: the zodiac label
  hovered (white), held (cyan), let go (white again), and released
  outside the window.
- `a_button_held_elsewhere_changes_no_label`: a frame with no label
  hovered is byte-identical with and without a held button, and a label
  reached with the button held elsewhere stays plain.
- `a_release_redraws_the_label_it_let_go`: `release` and
  `release_outside` ask for a redraw.
- `the_hud_forgets_a_held_button_with_the_lot`.
- `the_pet_picture_is_made_at_the_dialogs_view_size`: 246×193 for pets,
  200×300 for clothing and charms and with no dialog.
- `the_hud_runs_in_us_english`: the language, and no personality lift.
- `a_click_on_the_selected_sim_centres_on_it`.
- `space_and_n_select_the_next_sim`: Space centres without a click, `n`
  leaves the view alone, and a mode change keeps the selection.
- `a_closed_panel_opens_needs_again_on_the_next_pass` (0x51d082).
- `n_does_nothing_outside_live_mode`.

`src/app/tests/hotkeys.rs`:

- `n_selects_the_next_sim_and_only_a_first_key_down_does`: `n` and `N`
  are bound, and the count's first, repeat and release. Through
  `App::key`: Shift then `N` does nothing, a lone `n` selects, its repeat
  does nothing, and with a pie open `n` leaves the pie and the Sim alone
  and is not counted.
- `an_open_pie_takes_tab_and_space_before_the_lot_hotkeys` now lets go of
  the keys before the lot's Space.

Install-gated:

- `tests/integration/native_hotkeys.rs`: Space plays no click.

## Residuals

- **The language in `sims-ui`.** `draw_personality` takes `US_ENGLISH`
  in `sims-ui`'s `hud/draw.rs`. It should take `Hud::language` once
  `Snapshot` or `Controls` carries one.
- **The pet picture's first frame.** `sims-ui`'s `ShopPickerDialog`
  measures its text on its first draw. A first picture made at the
  default measures shows for one frame before the host makes it again.
  Measuring at open needs `sims-ui`.
- **Co-op Space and the selection outside the roster** have no test:
  the co-op path needs a lockstep batch, and the open pack has no
  visitor to select.
- **Signal 0xe4's gate** `[+0x8c]` (0x4f66cb) and the notifier timers'
  intervals were not read; the port follows on every pass.
- **The pie's Space click.** 0x51ba5d selects through 0x445501, which
  plays no click. The port's pie Space still plays `UI_click` for
  another Sim (unchanged here, not traced past 0x51ba62).
- **`q s t v`** (Decision 6).
- **Keys taken elsewhere.** The port counts a key toward `[lot+0x170]`
  where it reaches the lot's hotkeys, and not while a pie is open. 1.91
  counts in the lot window's `OnKeyDown`, whose exact focus rules against
  dialogs were not read.
- **Other lot hotkeys with a pie open** (mode keys, F-keys) still reach
  the lot in the port, unchanged here; 1.91's pie has the keyboard.

## Roadmap

- **Closed:** `pointer_down` on the panel's labels; the pet picture's
  size; selection follow (verified every pass; #708's flag-8 reading
  corrected); Space's gate, centring and silence; `n` and `N`; what sets
  `[lot+0x170]`.
- **Next:** `sims-ui` taking the host's language; the pie's Space click;
  `q s t v` if their effects matter.
