# Every stale Options control press is dropped; Water flatness stays out until the basin goes

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-game/src/hud/{pointer.rs, dialog_input.rs}`
  - `crates/sims-game/src/game/tests/ui_sounds.rs`
  - this ADR (no `sims-vm` change)

This closes the Options residual of
[the Terrain history and Options help label entry](20261207-terrain-history-no-lock-or-funds-and-options-help-label-clicks.md)
(#864). It also records why item 7 of the Pool/Water report in
[the Build bypass entry](20261204-sims-vm-build-bypass-pool-water-coop-mask.md)
(#821), Water flatness, stays unported.

`Saved::FORMAT`, `SNAPSHOT_FORMAT` and `PROTOCOL_VERSION` are unchanged.
There are no public API changes.

All addresses are Complete Collection 1.91, read statically from
`cache/harness-runtime/sims-image-00400000.bin`.

## 1. Stale Options presses

**Before.** #864 dropped a stale press on an Options help label. A stale
press is one laid out before `F10` collapsed the strip, before the mode
changed, or before another tab opened. The panel's other controls still
took such a press. They clicked, acted on the setting, held an action
button for its release, or captured a slider drag.

**Now.** `Hud::press` asks `Hud::stale_options_press` before the press
clicks. That covers every command the Options panel lays out:

| Control | Laid out on |
|---|---|
| Neighborhood, Save, Quit (`0x514101..0x514235`) | every tab |
| Graphics, Sound and Play tab buttons (`0x514236..0x514374`) | every tab |
| Graphics checkboxes, detail radios and their labels (`0x514578`, `0x514867`) | Graphics |
| Volume sliders and their rows (`0x515067`) | Sound |
| Play checkboxes, their labels and Reset Tutorial (`0x5155c3`, `0x515939..0x515a59`, `0x515b88`) | Play |

A press on any of these is stale in three cases:

- the mode is not Options;
- the strip is collapsed;
- the control sits on one tab's subpanel and that tab is not open.

A stale press neither clicks nor acts. The slider capture asks the same
question, so a stale slider takes no drag. The function
`options_control_tab` replaces #864's `options_help_tab`, which covered
the help labels only.

**Captures and the port's own buttons.** A press can also be fresh while
its control goes stale before the release, for example a held Quit
followed by `F10`:

- `release_options_action` lets a stale action button go without acting;
- the slider drag (`Hud::hover`, `drag_slider`) and `release_slider` set
  nothing for a stale slider, and the release still ends the capture;
- the port's Saves and Co-op strip buttons are not 1.91 controls. They
  sit on the expanded Options strip, so they take no press and open
  nothing at release unless that strip is shown
  (`Hud::options_strip_shown`).

**Reach.** `Game` relays the panel out right after a tab press or
`Game::set_mode`. Through `Game`, a stale tab or mode is therefore
reached only by a change that does not redraw the panel. `F10` does not
redraw it (`Game::toggle_panel`), so that case is reachable directly. The
guard sits in `Hud`, so it holds however the controls change.

**Test.** `every_stale_options_control_is_silent_and_inert` runs on
Graphics, Sound and Play. For each tab it makes the layout stale in each
of the three ways and presses every Options control it laid out. The
tab and mode cases change the controls without a redraw. Each press must
leave no sound, no pointer capture, an unchanged `OptionsState`, and the
same mode and strip. The press is followed by a drag 200 px to the right,
which a captured slider would follow. The tab case runs against both
other tabs. Without the guard, each of the three cases fails:

- collapsed: Neighborhood is held;
- another tab: Shadows clicks;
- another mode: Neighborhood is held.

`an_options_capture_gone_stale_before_its_release_does_not_act` covers
captures. It holds Neighborhood, Save, Quit and Reset Tutorial, the Fx
slider, and the Saves and Co-op buttons, then makes the panel stale
before the release. Nothing acts. A stale press on Saves or Co-op takes
no capture, and the same release on a panel that is not stale does act.
Without the fixes, each part fails: Neighborhood's release fires, the
slider moves, and Saves is held.

## 2. Water flatness (#821 item 7): not ported

**1.91.** At the press (`[esi+0x2c] == 0`), the Water tool checks the
press tile against the lot's edit bounds (`0x49751e..0x49754d`). If it is
inside, the tool stores that tile's four corner heights (`0x490436` on
`[0x6e552c]+0x14`) as one dword at `+0x44` (`0x49754f..0x49758d`).
Otherwise it zeroes them (`0x497592..0x497599`). The paint validator
`0x498310` then refuses with message `0x11` (`0x498681`) in two cases:

- the stored reference is not flat: its four bytes differ
  (`0x49838e..0x4983a6`);
- any tile of the drag, wet or dry, does not have exactly those four
  corner heights (`0x49849f..0x4984cf`). This check runs before the
  object test and the pool-byte test.

The removal validator `0x498127` reads no heights. So pond water in 1.91
lies on flat ground at a single level, and painting never changes the
terrain. Report item 9 says the same: 1.91's Water edits only `Arry 10`.

**Why it stays out.** The port's paint lowers each editable corner of the
painted tiles by one, and its removal fills that basin back in (item 9,
port-only, `water.rs`). A probe on a lot flat at height 3 shows the
effect. After a 2×2 paint at `(5,5)..(6,6)`:

- every pond tile has corners `[2,2,2,2]`;
- every dry tile next to it slopes, for example `(7,5)` at `[2,2,3,3]` and
  `(4,5)` at `[3,3,2,2]`.

Under 1.91's rule, that breaks two drags that 1.91 itself allows:

- a paint pressed on a bank tile is refused, because the reference is
  not flat;
- a paint pressed on flat ground further out is refused as soon as the
  drag reaches the bank or the pond.

Porting item 7 alone would therefore refuse ponds that 1.91 lets you
extend. The check is small, but it only matches 1.91 once Water stops
changing heights. That means dropping the basin depression and fill
together with its commit re-check, history, grass and render
consequences. Doing that changes the terrain semantics, so it is not a
contained validator fix.

**Reopen** when item 9 is taken on. Then, in one change:

1. drop the basin from `water_drag`, so `height_changes` and
   `grass_changes` stay empty;
2. record the press tile's corners in the plan, from `rect[0]`, which is
   the press tile in `sims-game`. Use zeros when the press is outside
   the bounds `0x49751e..0x49754d` reads (`[0x6e5528]+0x70..+0x7c`, each
   side exclusive);
3. refuse a paint when the reference is not flat, or when any tile of the
   rectangle has other corners. Removal is unchanged.

Its tests: a sloped tile refuses the whole drag, a flat tile at another
height refuses it, a sloped press tile refuses it, removal ignores
heights, and a second paint extends the first pond.

**Saved lots.** Ponds painted before that change are stored with their
lowered vertices and sloped banks (`Arry 10` and the height array are
both saved). After the change, the flatness check would still refuse an
extension of such a pond. The change has to say what happens to those
lots. One option is to leave old ponds as they are, which 1.91 would
refuse too for terrain shaped that way. The other is to level a stored
basin on load, which needs a `Saved::FORMAT` bump.
