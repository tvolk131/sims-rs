# Help balloons take no press; the panel takes right presses

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:** `crates/sims-ui/` and `crates/sims-game/` (not `tests/ratchet.txt`).
  `sims-viewer` is not edited, but it shares `hud::press` (see (a)).
- **Closes:** the two residuals of
  `20261203-relationships-dblclick-center-camera.md`: other right presses
  on the panel, and a sliding help balloon's hit test.
- **Amends:**
  - `20261130-hud-portrait-tooltips-and-follow.md`, Decision 2. The
    portrait's follow toggle (`0x1b` → `0x51c4c3`) is a **right press** in
    1.91, not a double-click. A double-click is a second left press.
  - `20261121-live-subpanels-and-help-balloons.md`, on a direct left press
    on the balloon being absorbed. In 1.91 the balloon takes no press. It
    hands every press to the lot view.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. The ratchet's 28
scenes are byte-identical and `ratchet.txt` is unchanged: no scene presses
a balloon or right-presses the panel.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

| Item | Where | 1.91 | Result |
| --- | --- | --- | --- |
| A sliding balloon's hit rectangle | none needed | draw `0x50f882` clips the bitmap; the window rect never moves | **Verified, no change** |
| A press on a balloon | `hud::press_covers`, `Hud::takes_press`, `Game::press` | `cWinHelpBalloon` `+0xe4` `0x5dd85f`, `+0xe8` `0x5dd89e` hand it to the parent, the lot view | **Ported** |
| Balloon over the panel | `hud::press` and friends skip balloons | the lot view lists the control panel ahead of the balloons | **Ported** |
| Right press on the panel background, subpanels and buttons | `hud::right_press`, `Hud::right_press` | `0x525be1` (control panel, live panel); button `0x5e4bd6` returns 1 | **Ported**: taken, no drag |
| Right press on a portrait | `Command::ToggleFollow` | `0x5e4bd6` → `0x1b` → `0x51b83d` → `0x51c4c3` | **Ported** |
| Double-click on a portrait | `Game::double_click` | `0x5e4b9a`: a second left press | **Ported**: no follow |
| Right press on an action icon | `Hud::right_press` → `press_queue` | `+0xe8` = `+0xe4` = `0x4cb406` → `0x4cb126` | **Ported**: cancels |
| Right press on the camera strip | `Hud::right_press` | `cWinCamera` (vtable `0x66a334`) keeps the base `+0xe8`, up to the control panel | **Ported**: taken |

## The window system's presses

- **The event kinds.** `WM_LBUTTONDOWN` is kind 7, `WM_RBUTTONDOWN` kind 8
  and `WM_LBUTTONDBLCLK` kind 9.
  - DoModal (`0x5dc9a9`, jump table `0x5dcc5d`) calls the window under the
    pointer at `+0xe4`, `+0xe8` and `+0xec` respectively.
  - A window under capture (`[mgr+0x20]`) gets the event. Otherwise the hit
    test `0x5dccc5` walks the root's children from the head of the list. A
    child needs flags 1 (shown) and 2 and its `+0x70` contains test, and the
    walk descends into its children.
  - Before the dispatch, `0x5d9ab0` sends leave and enter (kinds 25 and 24,
    slots `+0x10c` and `+0x108`) when the window under the pointer has
    changed. So a button is already "pointer over" at its press.
- **The base window.**
  - `+0xe4` (`0x5dd85f`) hands a left press to the parent, with the point
    moved into the parent's frame, unless flag 8 is set.
  - `+0xe8` (`0x5dd89e`) always hands a right press to the parent. With no
    parent it returns 0.
- **List order.** AddChild (`0x5dc2c5` → `0x5dc33c`) runs the child's
  `+0x1c` (set parent) and `+0xc` (create) first. Only then does it insert
  the child at the head of the list, after any children flagged 0x10000.
  So a child added later is hit first.

## (a) A help balloon and its hit rectangle

- **The class.** `cWinHelpBalloon` has vtable `0x66bc84` (ctor `0x50f6f2`,
  `0x50f731`). Its init `0x50f7cd` clears flag 0x10 and sets the size
  0x22f × 0x7f.
- **The slide moves only the bitmap.**
  - The draw is `0x50f882` (slot `+0x164`). With Interface Effects off, the
    slide clips the source rectangle and offsets the destination's top by
    `round(height × (1 − p))` (`0x50f8e6..0x50f909`, blit
    `0x50f9d7..0x50fa39`).
  - The window rectangle `[+0x7c..+0x88]` is never moved.
  - The fade-in `0x50fa95` shows the window at once (`+0x94` at
    `0x50fabc`). The draw hides it only at the end of the fade-out
    (`0x50fa61`: `+0x98`, `0x5de0d0(0)`, `0x50fbdf(0)`).
  - So the balloon's window is where it is laid out from the first frame of
    its slide in to the last of its slide out. Hit testing it where it is
    laid out, as the port does, is right. Nothing needed to change here.
- **It takes no press of its own.**
  - The class keeps the base `+0xe4` (flag 8 is clear) and `+0xe8`. Both
    hand the press to the parent.
  - Every balloon's parent is the lot view (`[[0x6f2a58]+0x84]`, vtable
    `0x668d74`):
    - the live panel's, added at `0x51a0b5`, in the live panel's `+0xc`
      `0x518665`;
    - the Options panel's, at `0x51401b`;
    - the camera strip's, at `0x5038f3`.
  - So a left press on a balloon is the lot's (`0x4d1f26`). A right press
    arms the lot view's camera drag (`0x4d1fe4` → controller `+0x18`
    `0x4d4d23`).
- **The panel is in front of the balloons.**
  - The control panel (vtable `0x66ad44`) is added to the lot view at
    `0x4f4b65` (and `0x4faf30`).
  - Its `+0xc` (`0x509a95`) makes the live panel (`0x509dd9`), whose `+0xc`
    adds the balloon to the lot view. That happens before AddChild inserts
    the control panel.
  - So the control panel is nearer the head of the lot view's list, and is
    hit first wherever the two overlap.
- **Before the press.** Moving onto the balloon leaves the live panel, and
  its leave handler (`0x51d2ee`) shuts the balloon. The port already does
  this on hover (`20261121-live-subpanels-and-help-balloons.md`).

### Decision

- **sims-ui:**
  - `hud::press`, `hud::right_press`, `hud::slider_at` and
    `hud::disabled_panel` skip help balloons (`Kind::Balloon`,
    `Kind::OptionsBalloon`). A control under a balloon takes the press.
  - New `hud::press_covers`: as `hud::covers`, without balloons.
  - `hud::covers` and `hud::hovered` are unchanged. The pointer is still
    over a balloon for hover, the Buy cursor and the camera's focus.
  - `sims-viewer` calls the shared `hud::press` before its own
    `hud::on_balloon` check. So in the viewer too a press where a balloon
    lies over a control now reaches the control, as in 1.91. Its press on a
    balloon over the lot still stays the viewer's and does not dismiss.
- **sims-game:**
  - New `Hud::takes_press`: as `Hud::covers`, with `hud::press_covers` for
    the panel's items.
  - `Game::press` sends a press to the panel only when `takes_press`. A
    press on a balloon over the lot goes on to the lot. The lot path shuts
    the balloon with `UI_whoosh`, as the pointer's move onto it does in
    1.91.
  - `Hud::press` no longer spares a balloon from the dismissal on a press
    that finds no control outside the subpanel.

## (b) Right presses on the panel

The `+0xe8` handlers of the live panel's windows:

| Window | Vtable | `+0xe8` | Effect |
| --- | --- | --- | --- |
| Control panel | `0x66ad44` (ctor `0x5099a0`) | `0x525be1` | `mov al, 1; ret 0xc`: taken |
| Live panel | `0x66c618` (ctor `0x518227`) | `0x525be1` | taken |
| Camera strip `cWinCamera` | `0x66a334` (ctor `0x50333e`) | base `0x5dd89e` | up to the control panel: taken |
| Button | `0x673e38` (ctor `0x5e3844`) | `0x5e4bd6` | posts `0x1b` if `+0x169` (pointer over) and `+0x168` (enabled); returns 1 either way |
| Portrait | a plain button (`0x5189ca..0x518a38`) | `0x5e4bd6` | `0x1b` to the live panel |
| Personality row | `0x66c7c4` (a button) | `0x5e4bd6` | `0x1b`, which the live panel ignores |
| Relationships card | `0x66d574` | `0x528bbf` | centres (#734) |
| Action icon | `0x6689c0` | `0x4cb406` (= `+0xe4`) | if not mid-slide (`[+0xf0]`), cancels (`0x4cb126`); returns 1 |
| Event owner's icon | `0x669c90` | taken | already ported (`lot_window_takes`) |
| Picture-in-picture | `0x66cec4` | taken | already ported |

- **The live panel's listener** (`+0x12c` `0x51b7f6`) handles code `0x1b`
  at `0x51b83d`. It finds the sender's index in the portrait list
  (`[esi+0xf0..0xf4]`), then calls `0x4e97dc(i)`, `0x4e9608` and the
  follow toggle `0x51c4c3`. A sender that is not a portrait does nothing.
- **Portraits.** They are made at `0x5189ca` (`new 0x194` → `0x5e3844`),
  shown with `+0x94`, and added to the live panel at `0x518a38`, eight
  slots. They have no class of their own and never set `+0x16e` (the
  double-click post, set only by `0x5e4b80`, which the live panel never
  calls). So:
  - a portrait's double-click (`0x5e4b9a`) runs its left press again;
  - its right press toggles the follow.
- **So in 1.91 a right press anywhere on the panel starts no camera drag.**
  The port started one everywhere except a Relationships card.

### Decision

- **sims-ui:**
  - `hud::right_press` answers every press on the panel:
    - a card gives `Command::CentreOnRelation`;
    - a portrait gives the new `Command::ToggleFollow { sim }`
      (presentation only, so co-op sends nothing);
    - anything else the panel's items cover gives
      `Command::Refused { error: false }`, a press taken that does nothing.
  - A balloon over the lot, and empty space, give `None`.
- **`Hud::right_press`** (now `&mut`):
  - The status band, the camera strip, and the save and co-op buttons take
    the press. The band and the two buttons are the port's own; they take
    left presses too.
  - An action icon in Live mode runs `press_queue`, as a left press does:
    the cancel, `UI_error` for a pet's icon, nothing for a pressed or
    cancelled one. It shuts the balloon like a left press on it. An icon
    still sliding into its place (`[+0xf0]` set) takes the press and
    cancels nothing, so no drag starts on it either.
  - The Buy and Build catalogs and the dispose popup take the press.
  - A stale card, a portrait laid out before the strip collapsed or the
    mode changed (`Controls::takes_help_press`: portraits are on the strip,
    shown only expanded in Live mode), and a portrait of someone no longer
    in the household are taken and do nothing.
  - A modal dialog, a non-modal one under the pointer, and an open pie menu
    leave the press to the host, as before.
- **`Game::right_press`** maps `Refused` to a taken press, redrawn only
  when it shut a balloon. It runs the rest through `Game::command`.
  `ToggleFollow` runs `Game::toggle_follow`.
- **The app** asks `Game::right_press` first. A press it takes starts no
  camera drag.
- **`Game::double_click`** now only selects a word in a dialog's text
  field. `Game::forget_pressed_portrait` and the app's call to it before a
  shell press are gone: they served only the double-click follow.
  `Hud::pressed_portrait` stays for the Ctrl press's biography.

## Tests

All tests are install-free.

- **sims-ui** `hud/tests/balloons.rs`,
  `a_balloon_takes_no_press_and_the_panel_takes_right_presses`:
  - Above the panel, a balloon is covered but not `press_covers`. Neither
    press finds anything there.
  - Over the panel, the panel takes the press.
  - A balloon laid over a button does not hide it.
  - A portrait's right press gives `ToggleFollow`, a button's gives
    `Refused`, and empty space gives `None`.
- **sims-ui** `hud/tests/parity.rs`: a right press on a panel button that
  is not a card is now `Refused`. `command.rs`: `ToggleFollow` does not
  change the simulation.
- **sims-game** `game/tests/panel_presses.rs`, on the open pack:
  - `a_press_on_a_help_balloon_reaches_the_lot`: with a portrait's tip
    open, a point on the balloon over the lot is `covers` but not
    `takes_press`. A right press there is the host's. A left press reaches
    the lot and shuts the balloon with `UI_whoosh`.
  - `a_right_press_on_the_panel_is_taken_and_does_nothing_elsewhere_than_a_portrait`:
    the panel's background and a button take the press, with no redraw,
    view change, controls change, follow or sound. The lot does not.
  - `a_right_press_on_an_action_icon_cancels_it_as_a_left_press_does`:
    while the icon slides in, the press is taken and cancels nothing; in
    place, it cancels.
- **sims-game** `game/tests/tutorial_and_portraits.rs`:
  `enter_and_a_portrait_right_press_toggle_the_follow_and_scrolling_ends_it`
  replaces the double-click test. A double-click follows no one. Two right
  presses follow and stop. A strip collapsed before the redraw takes the
  press and follows no one. A modal in front leaves the press to the host.
- **sims-game** `game/tests/relationships_centre.rs`: a stale card (strip
  collapsed, another panel) is now taken without moving the view.
- **sims-game app** `app/tests/pointer_drag.rs`,
  `host_right_press_on_the_panel_starts_no_drag_and_on_a_portrait_follows`:
  - A right press on the panel's background starts no drag.
  - One on a portrait toggles the follow and starts no drag.
  - One on the lot still drags, and so does one where a portrait's tip
    balloon lies over the lot. The pointer's move there shuts the balloon
    first, as in 1.91 (`0x51d2ee`), so this checks the whole path, while
    `panel_presses.rs` checks the open balloon itself.
- **sims-game install tests** (`SIMS_INSTALL`), which said the balloon
  absorbs a press:
  - `goth/control_panel.rs`: a Fame balloon's centre is `covers` but not
    `takes_press`.
  - `goth/panels.rs`: the sign's press shuts its balloon again, and a
    press on the reopened balloon over the lot is the lot's and shuts it.

## Residuals

- **Hover over a balloon.** In 1.91 the pointer over a balloon is over the
  balloon's window. Whether its mouse move reaches the lot view (and its
  hover highlight) is not read here. The port keeps the balloon as covering
  the panel for hover, the Buy cursor and the camera's focus.
- **Dialogs.** A right press on a non-modal dialog, or with a modal one up,
  is still left to the host's checks. The dialog windows' `+0xe8` handlers
  are not read here.
- **The Buy and Build catalogs.** The port takes a right press on them,
  the dispose popup and the Options strip as the panel's. That rests on
  their windows keeping the base `+0xe8`, which hands the press up to the
  control panel (`0x525be1`). Their own `+0xe8` slots are not read here.
- **The enabled check.** `0x5e4bd6` needs the button enabled (`+0x168`).
  The port's portraits are always enabled, as the live panel leaves them.
- **`sims-viewer`** keeps its own exemption for a press on a balloon over
  the lot (`hud::on_balloon`). Making that press reach the viewer's lot is
  outside this record's scope.
