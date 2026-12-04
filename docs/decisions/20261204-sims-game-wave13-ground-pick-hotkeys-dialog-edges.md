# The ground point finds its tile on the terrain, the lot's q, s and v keys, the pie's held keys, a key on a simulation dialog presses its button, and a balloon restarts the edge scroll

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/` only.
- **Follows:**
  - [Space and the one-button dialog](20261204-sims-game-wave12-zoom-global-space-dialog-thumb-resample.md) (#776);
  - the residuals left by #707 (the flat ground pick), #716 and #727 (the lot's keys and the pie's keys), and #745 and #749 (dialog keys and the help balloon).

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` stays 12 and `ALBUM_FORMAT`
stays 2. The co-op wire is unchanged. The ratchet's 28 scenes are
byte-identical and `ratchet.txt` is unchanged. No simulation hash moves.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

| Item | 1.91 | Result |
| --- | --- | --- |
| The ground point under the pointer | `0x4aa713` takes the terrain's tile search (`0x4a955d` / `0x4a99f9`) as a view point and turns it in about 1023 | **Ported**; it was the flat floor, off by one sixteenth at rotations 1–3 |
| `q`, `s`, `t`, `v` on the lot | Quit prompt, shadows, frame rate, build version | **Ported** `q`, `s`, `v`; `t` is not |
| The `0xe4` key gate | Already matched | Unchanged |
| Z and F11 with a pie menu open | Message `0xd8` has no listener there | Already swallowed; now tested |
| Held keys on an open pie menu | `0x5d678c` takes each auto-repeat as a press | **Ported** for Tab, Space and Escape |
| A key on a simulation dialog | `0x524928` presses the button; a 200 ms timer (`0x5248a8`) answers | **Ported** for modal simulation dialogs |
| Moving from the lot onto a help balloon | The lot view's leave resets its edge scroller; the balloon's enter starts it again | **Ported** |
| Raise and Lower terrain | Shift flips the tool; Control picks a jittered brush that draws from the simulator's random stream | **Not ported** (§6) |

## 1. The ground point finds its tile on the terrain (#707)

`sims_render::unproject_terrain` already ports the terrain tile search, the
coarse pass `0x4a955d` and the fine pass `0x4a99f9`. It returns a lot point
turned about 1024 fine units.

The pick's caller `0x4aa713` uses that point as a *view* point. The
simulator's sprite pick (`sims_vm` `Lot::sprite_pick`) turns its ground
point in with `turn_fine`, about 1023. So `pick::ground` now:

1. searches the terrain under the pointer (`unproject_terrain`);
2. falls back, off the terrain, to the flat floor (`unproject_fine`), lifted
   by the floor height times `level - 1`;
3. turns the result back to a view point (`rotate_fine`), and then into the
   lot about 1023 (`from_view`).

Before, the port:

- took the flat floor whatever the terrain;
- turned it in about 1024, one sixteenth off at rotations 1–3;
- rounded the fraction where 1.91 truncates it.

The tests cover:

- a tile's middle on flat ground at every zoom and level;
- the truncated sixteenths;
- the turn about 1023 at every rotation;
- a raised plateau, and a single raised vertex pulling its neighbours;
- a tile's corner off the lot.

`pick::at`, `pick::at_over` and `pick::sprite` take the lot's terrain shape.

**Residuals:**

- The x87 precision of the search's divisions is not verified against a
  capture. The port's `f64` matches every test point.
- The search reads the lot's terrain as it is now, with the drawn frame's
  camera and pick buffers. For the one frame between a terrain edit and the
  next draw, a pick that falls back to the ground can read the new heights
  against the old frame.

## 2. The lot's character keys (#716, #727)

The lot view's character handler reads these keys:

- **`q`**: the Quit prompt (`0x4f290d`). It is the same prompt as the
  options panel's Quit. It asks to save first when the lot has changed and
  can be saved, and there is no Save Card step in edit mode.
- **`s`**: flips the shadows flag (`0x6f0188`), the one the Graphics
  options set.
- **`t`**: shows a frame rate label timed by the wall clock. It is **not
  ported**: the port draws no frame-rate overlay.
- **`v`**: a build-version notice. Its text comes from STR# 154 (the
  miscellaneous strings, as `sims_ui::album::MISC_STRINGS`): 0-based entry
  11 (`Build Version`) as the title, then entry 10 (`The Sims Complete
  Collection`), a line break and the build date `Oct 12 2005, 14:31:23`. The
  install's `UIText.iff` was checked. The notice holds the simulation as
  any modal dialog does.

The port ignores an auto-repeat of `q`, `s` and `v`. That is a port
choice: in 1.91 a held key repeats its action.

**The `0xe4` gate** already matched the port, which is unchanged there.

**Z and F11 with a pie menu open.** They go out as message `0xd8`. While the
pie has the keyboard nothing listens for it, so both are swallowed. The port
already did this; it is now tested, with and without repeat.

## 3. The pie menu's held keys (#727)

The pie's key handler `0x5d678c` takes each `WM_KEYDOWN`, auto-repeats
included, as a press. The port dropped repeats on an open pie. Now:

- **Tab** held repeats the pie's appear (two `PIE_APPEAR` sounds for a press
  and one repeat).
- **Space** held picks the next Sim each time and reopens the pie at the
  same point.
- **Escape** held acts on an open pie (`escape_acts`).

**Residuals:**

- An Escape repeat with no pie open is still dropped.
- While the co-op re-press of a pie is pending (`pie_repress_pending`), a
  Space repeat is swallowed: the pie cannot open again for a Sim whose
  selection has not run yet. Other keys' repeats go on as usual.
- A Space whose selection is refused (`cycle_next_sim` returns `None`)
  reopens the pie for the Sim still selected at once, so no re-press waits
  on a batch that will never come. A co-op command dropped by the host
  forgets a pending re-press for the same reason; that pie does not open
  again.

## 4. A key on a simulation dialog presses its button (#745)

In 1.91 a key bound to a simulation dialog's button does not answer at
once:

1. `0x524928` presses the button, which draws pressed.
2. It arms the dialog's 200 ms timer, `0x5daf06(dlg, 0xc8, 0)`.
3. The idle pass pumps the timer. When it fires, `0x5248a8` answers with the
   button.

A second key within the 200 ms is refused, because the dialog is already
pressed.

The port now does the same for a **modal** simulation dialog:

- `Hud::confirm_key` records the press (`KeyPress`) instead of answering.
- `Game::dialog_confirm_key` and `dialog_submit` arm it at the game clock.
- `advance_while` answers it once 200 ms have passed (`take_key_answer`).
  It wakes for that.
- A later key before then is refused.
- An options or UI dialog in front holds the answer back.
- The press belongs to its widget. When the dialog is answered, shown anew
  (even the same caller's same prompt) or restored away, the press goes
  with it and answers nothing.
- The widget has one timer, which `0x5daf06` sets anew. So the press
  replaces the 40-second auto-answer: a key in that timer's last 200 ms
  answers with its own button. The button the timer would press is kept:
  if the key's answer cannot be sent (the co-op host's queue full), the
  40 seconds start again.
- Offline, the answered tick runs again at once and the pacing restarts, as
  after the auto-answer. The time the dialog held the game is not caught
  up.

**Residuals:**

- The pressed look of the button is not drawn.
- There is no draw gate: 1.91 pumps the timer from the idle pass, which also
  draws, so a frame is drawn before the answer. The port answers on the game
  clock, without waiting for a frame.
- Non-modal dialogs and their text fields still answer at once.
- In co-op the press runs on the peer that took the key. Its answer is sent
  as a command when it comes up, so the host's auto-answer can still win if
  it runs out first.

## 5. Moving from the lot onto a help balloon restarts the edge scroll (#749)

A help balloon (`cWinHelpBalloon`) hands its pointer moves to the lot view.
Entering it is still a window change:

- **The lot view's leave**, `0x4d2436`, resets the edge scroller
  (`0x4d5173`), unless the pointer moves on to the control panel.
- **The balloon's enter**, `0x5dd9e9` → `0x4d24b7`, puts the lot view back
  in its scroll mode. In the edge band that start ends the follow
  (`0x4d53f7` / `0x51ea7a`), as any start of an edge scroll does.

`Game::hover` now resets the scroller (`edge_scroll_rem = None`) when the
pointer moves from the lot proper onto a balloon. The next `edge_scroll`
starts afresh and ends the follow.

Moving from the panel, between two balloon points, or from a balloon back
onto the lot resets nothing.

**Residual.** The flag `[lotctl + 0x66]`, read on the leave path, is not
identified. The port takes it as clear.

## 6. Raise and Lower terrain: left as a residual

The bonus item is not ported:

- **Shift, not Control, flips Raise and Lower.** The port uses Control.
- **Control picks a jittered brush** whose offsets draw from the
  simulator's random stream (`0x6e54ac`). Drawing from it from `sims-game`
  needs a `sims-vm` entry point, which is out of this scope.
- **The held tool steps on pointer moves:** at the press, again after
  400 ms, then every 100 ms.
- Neighbouring vertices and the undo grouping of a held stroke are not
  verified.

Porting the Shift flip alone would leave Control's brush wrong in a new way,
so the tool is left as it is for a change that can reach the random stream.
