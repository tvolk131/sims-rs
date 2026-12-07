# A held bar press hovers no lot, and the help triggers click

*Decided 2026-12-06.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/src/neighborhood/` and
  `crates/sims-game/src/hud/`.
- **Closes:** the neighborhood bar's hover capture, from
  [#807's residuals](20261204-sims-ui-stale-hover-press-hygiene-and-balloon-residuals.md),
  and the two window classes left unchecked by
  [#765](20261203-sims-game-ui-sounds-batch2-3-and-clickability.md):
  the help triggers with the inventory items, and the Options volume
  sliders.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture. Class names
come from the image's run-time type information.

## 1. The neighborhood bar holds the pointer's moves

The travel bar already kept a held press's moves (`0x5da9e3`), but the
regular bar did not. While it held a press, the shell still hit-tested
the lot map, so a drag from a bar button lit the lots under it.

Now `NeighborhoodShell::hover` treats a held bar press
(`NeighborhoodChrome::pressed`) like the pointer over the bar: no lot
hovers until the release. Any press that either bar takes also drops a
lot that was hovered before it: a held button, a press on the bar over
no button, and Magic Town's Bulldoze and Move In, which act on the
press. That happens when the host sends a press with no move first. The release changes nothing else, and the next move hovers
lots again.

A modal that opens while a bar holds a press takes the press when it
opens. This covers the Credits, a shell dialog, the Save Manager, the
Photo Album and the import picker, which all call `release_bar_pointer`
as the co-op lobby already did. So a modal closed before the mouse-up
leaves no press for the release to fire. `release` and
`release_outside` also let both bars' presses go whenever a modal is
open. A map switch drops the regular bar's press as well as the travel
bar's. Without these, a capture left over from before the modal or the
switch would keep every lot from hovering.

## 2. The help triggers and the inventory items click

Every help balloon trigger and every inventory item derives from
`cTSWinBtn`. None of them changes the sound mask (+0x150, 9 from
`0x5e38a9`). None of them sets its own sound names (`0x5e4931`,
`0x5e48c5` have no callers in the panels), and none is ever disabled
(+0x168). So the press clicks (`0x5e44a8`, `UI_click`).

| Trigger | Class | Press handler |
| --- | --- | --- |
| Needs and pet needs | `cWinMotive` (vtable `0x66c1a8`) | `0x50e854` → `0x5e4478` |
| Personality rows | `cWinPersonality` (`0x66c7c4`) | `0x50e854` → `0x5e4478` |
| Interests | `cWinInterest` (`0x66bac8`) | `0x50e854` → `0x5e4478` |
| Relationship cards | `cWinRelationship` (`0x66d574`) | `0x50e854` → `0x5e4478` |
| Inventory items | `cWinGift` (`0x66b73c`) | `0x50e854` → `0x5e4478` |
| Report card, job skills and gadgets, pet skills, fame controls | `cFlashyBtn` (ctor `0x52c60d`), or `cPerformanceBtn` for the performance | `0x5e4478` |
| Sign | `cTSWinBtn` (`0x519df1`) | `0x5e4478` |
| House labels | `cTSWinBtn` (`0x52df1e`) | `0x5e4478` |

`0x50e854` only forwards to `0x5e4478`. The hover bit (4) and the release
bit (2) are not in mask 9, so the only sound is the press click.

In the port, `button_sound` now clicks for every item whose command is
`Command::Help` or `Command::SelectInventoryItem`. The click plays where
the other buttons' does, before the command. A stale trigger that
`Hud::press` drops (a hidden control, or a collapsed or changed strip)
plays nothing, as there is no button there. An inventory item laid out
before the strip collapsed, the mode changed or another panel opened is
dropped the same way: it neither clicks nor selects. A press that closes the open
balloon clicks and then whooshes (`0x50fb7f`), as in 1.91.

## 3. The Options volume sliders are silent

A slider is a `cTSWinSlider` (vtable `0x6758d4`). Its class hierarchy is
`cTSWinSlider`, `cTSWin`, with no `cTSWinBtn`, so `0x5e4855` never runs
for it.

- Press `0x5f6245`, drag `0x5f62ef` and release `0x5f6294` capture,
  map the point (`+0x1c0`) and set the value (`+0x1a8`, `0x5f65a5`).
- A changed value tells the Options panel (message 3, code `0xc`).
- The panel (`0x516624..0x5166ab`) passes the step to `0x4e6182`,
  `0x4e61bb` or `0x4e61f4`, which send sound kinds `0x25`, `0x26` and
  `0x27`. Those set the volume of a group and play nothing.
- Kind `0x25` also runs the day and night loop's update (`0x574978`),
  which is a background track, not an interface sound. It is already
  covered by
  [its own record](20261121-kind-25-volume-nudge-and-day-night-loop.md).

So the port's slider stays silent. `pressed_item` finds no button under
a slider, and a test pins that.

## Tests

- `neighborhood/tests/host_hooks.rs`:
  - `a_held_bar_press_hovers_no_lot_until_released`
  - `a_held_travel_bar_press_drops_the_hovered_lot`
  - `a_modal_over_a_held_bar_press_takes_its_release`
  - `a_modal_or_a_map_switch_takes_the_bars_press`
  - `a_bar_press_drops_the_lots_card_fade_and_rollover`
  - Both need `SIMS_INSTALL`, and both fail without the change.
- `hud/tests.rs`:
  `help_triggers_and_inventory_items_click_and_the_sliders_are_silent`
  covers each help kind, an inventory item, and a slider.
- `game/tests/ui_sounds.rs`:
  - `help_balloon_triggers_click_once` replaces
    `help_balloon_triggers_are_silent`, which pinned the old, silent
    press. It checks the click and whoosh at the press, a silent
    release, and a silent stale trigger.
  - `an_inventory_item_clicks_and_a_stale_one_is_silent`.
- The install-backed help-balloon tests in
  `tests/integration/goth/control_panel.rs` still expect a press to
  whoosh only. They need the click before it, and a click alone where a
  balloon is replaced in place. That file belongs to another track, so
  the update lands there.

## Residuals

None from either list. The Options panel's own help labels
(`Command::OptionsHelp`) were not in #765's list and are not checked
here.
