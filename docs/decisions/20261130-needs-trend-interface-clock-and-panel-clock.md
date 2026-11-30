# The needs trend on the interface's clock, and the live panel's clock

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/interface_clock.rs` (new) and
    `crates/sims-ui/src/needs_history.rs`
  - `crates/sims-game/src/hud.rs` and
    `crates/sims-game/src/game/{drawing.rs, tests.rs}`
  - `crates/sims-game/tests/{ratchet.rs, ratchet.txt}`
- **Track:** Game parity wave. This covers two residuals of the Scenario 4
  ratchet record of 2026-11-29: the motive trend arrows, and the panel's
  clock.

Public API changes:

- `sims_ui::interface_clock` (`InterfaceClock` with `tick`, `peek` and
  `now`, and `MAX_STEP_MS`);
- `sims_game::hud::Hud::interface_frame`;
- `sims_game::Game::interface_frame`.

No snapshot, store, save, envelope or protocol format changes. The
clock, the histories and the bars are interface state, and are not
saved, as in the original.

## Result

| scene | frame | panel |
| --- | --- | --- |
| Downtown, near (first) | 99.87% → 99.88% | 99.96% → 99.98% |
| Downtown, after the outfit | 99.80% → 99.81% | 99.59% → 99.60% |
| `night-interior-1` | 99.67% | 99.81% → 99.82% |
| `panel-needs-exact` | 99.12% → 99.14% | 99.79% → 99.87% |
| `pet-dog-near-1` | 97.55% → 97.56% | 99.39% → 99.44% |
| `pet-dog-near-3` | 97.65% | 99.38% → 99.39% |
| `pet-kneel` | 99.56% → 99.57% | 99.66% |
| `pet-kitchen` | 99.44% | 99.92% → 99.94% |
| `pet-groceries` | 99.60% → 99.61% | 99.23% → 99.28% |
| `pet-plate` | 99.37% | 99.33% → 99.35% |

Surface, objects and people do not move. Two more scenes have new
hashes with the same shares: Downtown near (the second) and
`pie-open-a`. The other 16 scenes keep their hashes. No floor is
lowered, and the floors above go up. The help topics dialog test stays
at 0 differing pixels.

Before this change, no frame of the ratchet showed an arrow. Across the
17 scenes that show the Needs panel, eight needs each, 60 needs' arrows
differed from the original's. Now 41 differ. The scenes left are listed
under Residuals.

## Decision 1: the interface's clock

The interface times its sampling and its fades on one clock object at
`0x6e54e0`. `0x4734ef` sets it up:

- `[+0]` the clock;
- `[+4]` how far it moved at the last tick;
- `[+8]` the system's count at the last tick;
- `[+0xc]` the number of ticks;
- `[+0x10]` the clock less the system's count;
- `[+0x14]` the most it moves in one tick, 2000 (`0x7d0`).

The main loop ticks it once a pass (`0x5d5e49` → `0x473509`). A tick
reads `timeGetTime` and adds the offset. If the result is more than
2000 past the clock (an unsigned compare), the clock moves 2000 only,
and the offset takes up the rest.

In the captures, a full pass is many seconds of wall time: the debugger
stops the game at every lot update, and a pass runs up to 30 of them.
So a full pass moves the clock exactly 2000 ms. That is two samples of
the needs at normal speed, and no fade is caught half done. A pass of
fewer updates moves it less (Decision 2).

`InterfaceClock` ports the tick. The HUD ticks it from the presentation
clock at each frame that runs the interface. The sampling pacer, the
fades, and the HUD's wakeups (`peek`) all read it.

## Decision 2: the replay runs the interface at the original's frames

A scene draws a still frame. The arrows it shows are the ones the
original's last frame drew. So the ratchet's replay runs the interface's
part of each frame the capture recorded (`Game::interface_frame`), with
no picture drawn. The steps are:

- **The pass's time.** A pass that ran `k` lot updates moved the clock
  `k` times the update period when `k` is under 30. That is the lot
  pacer's cap at `sim + 0xc4`: `0x46ce67` pushes 0x1e, and the idle loop
  at `0x46d9d6` takes at most that many. A full pass of 30 moved it 2000
  ms. The replay feeds it 30 s of system time, so the clock's step limit
  makes it 2000.
- **Repeated frames.** A frame listed more than once (as during the Help
  topics window) runs once for each listing, with no updates between.
- **Input order (model C).** An input the recording logged at update
  `T + 1`, where `T` is a frame, was handled in the pass that drew `T`.
  It was handled after that pass's lot updates and before its interface.
  The replay applies the input first, then runs the frame. This was
  checked against `night-interior-1`'s selection.
- **The panel buttons.** The panel buttons the recording pressed are now
  inputs (`Input::Panel`): the job and house panels in seg4j, and the
  Needs panel in seg4k.

A leg whose frames the capture did not record runs no interface passes.
Its frames' timing in the original is unknown, so its samples would be
guesses. Running the default schedule there gains a little on lot 96 but
loses on the scene home after the portal (see Residuals).

Three rules keep the replay the same whichever scenes stop it:

- **A stop.** A replay that stops at update `T` runs frame `T` only as
  running straight through would. A recorded pie menu at `T + 1` only
  marks the frame, so the stop reads it, and the resume sets it again.
  Any other input at `T + 1` changes the lot, so frame `T` is left for
  the resume, which applies the input first. No scene stops there today.
- **The strip.** A scene that opens or closes the strip for its
  screenshot has it put back before the replay runs on. The passes read
  the strip: the bars draw only while it is open. It goes back after the
  scene's classes are read, which read the strip as the screenshot had
  it. Before this, `pet-overview`'s closed strip stayed closed through
  the passes before `pet-dog-near-1`, whose screenshot shows it open.
- **The clock.** The replay's system count is a `u64` that only grows.
  Only the interface's clock wraps, as the original's does.
- **The panel.** A replay's scene no longer presses a panel button for
  its screenshot, nor presses the panel back after it. The Needs button
  samples the needs (Decision 3), so a press the recording did not make
  would change the histories of every later scene. A scene's `panel`
  must be the one the recording opened (`Input::Panel`), or the scene
  fails and says so. Every scene already was.

## Decision 3: opening the Needs panel samples at once

The Needs button's handler (`0x51d694`) does three things:

- it points both bar sets (`+0x128`, `+0x134`);
- it sets flag 1 (`0x4ceceb(1)`);
- it calls the live panel's update at once (`0x51d70e..0x51d727`).

So the bars take a sample at the press, before the frame. Flag 1 stays
set until the frame's update has passed the message on (`0x4ce409`), so
the frame's own update samples too.

Ours does the same at the press (`NeedsTrend::open_panel`, from the
HUD's press on the Needs button when it opens the panel in live mode).
It points the bars, samples, and drains the pacer. It reads the
interface's clock as the last frame left it, and the motives as they
stand at the press. The bars go to the Sim the last frame drew the
panel for (in co-op, the local player's). Then the next frame samples as usual, and once more
for flag 1. Only the press does this. A frame that finds the Needs panel
open without one (a pet's selection that switches the panel to it) does
not. A selection change still samples first and points after (`0x51d149`
→ `0x51d23f` → `0x51c5a6`).

The HUD keeps the selection the live panel's last update (or the press)
ran for, which the bars are pointed at, and the arrows the last timed
frame drew for it:

- a timed frame shows its arrows only for that selection;
- a still frame (no clock) shows the kept arrows only while the bars
  show, for that selection. A still frame that hides them (the strip
  closed) does not lose them for the next;
- after a selection change, neither shows any until an update has
  pointed the bars at the new Sim.

## Decision 4: an open pie menu holds the live panel's update

While a pie menu is open, the original's live panel neither samples nor
points its bars. The bars still draw, so their fades go on. The
interface's clock still ticks.

This was **measured, not traced**. The evidence:

- **The arrows.** `pie-open-a` shows the arrows that ours computes for
  the last frame before the press that opened the menu (leg 15387), on
  all eight needs. The trends match; the colours depend on the fades.
- **The key.** In seg4i, key p with the menu open did not pause the
  game. That is what a modal loop that keeps the keys would do.

The main pass calls the interface update through the lot shell's
vtable+0x24 (`0x5d5e79` → `0x4f59d5` → `0x4ce390`). The pie menu's own
loop was not found.

The HUD holds the update while its own menu is open (`Hud::menu`).
While it does, a due sample asks for no redraw and no wakeup, as no
frame could take it. A selection that changes under the menu (a co-op
player's) shows no arrows until the update runs again. Until then the
bars still hold the last Sim's trends. The replay opens no menu of its own, so it records the original's
(`Input::Menu`): opened at leg 15418, by the press that seg4h ended at
update 198, and closed at leg 16155, by the Escape that seg4j ended at
update 31.

## Decision 5: the live panel's clock

At `panel-house` the original shows 10:29. The Scenario 4 record says
ours showed 10:30. On the base of this change, ours already shows 10:29.
The traced rule, below, agrees with it, so nothing changes.

- **When the minute rolls over.** The lot update ticks the time object
  (`[[0x6e48bc] + 0x1c]`). Its words are the globals: hour at `+0x10`
  (global 0), minute at `+0x1a` (global 5), and the minute's count at
  `+0x1c` (global 6), 2 a tick. At 60 the minute goes up
  (`0x46d3af`). At the end of the update, signal 0xdb (0xdc on a new
  day) goes to the subscribers, synchronously (`0x46d4d3` →
  `0x40760d`).
- **What the interface does with it.** The lot shell's subscriber
  (`0x4f65bf`) takes 0xdb. Unless `shell + 0xf4` is set (`0x4f1b11`,
  outside play), it sets flag 0x2000 (`0x4f6816`) and refreshes the
  interface at once (`0x4ce41b`).
- **How the text is written.** The refresh formats the clock from the
  hour and minute (`0x4ce81c`, into `interface + 0x18`). The control
  strip's update copies that text into its own (`0x53b042..0x53b070`,
  `strip + 0x170`) when it changed, and redraws.

So the clock shows the minute of the last update before the frame. The
capture agrees:

- at seg4j update 500 (tick 117072) the globals read 22:25, with count
  0;
- at update 1000 (tick 117572) they read 22:41, with count 40;
- so at update 637 (tick 117209) the time is 22:29, with count 34.

Ours has the same globals at that tick and writes 10:29. The floor stays
at 99.99%.

## Tests

- `interface_clock`: the clock follows the system, moves at most 2000 a
  tick, and `peek` does not tick.
- `needs_history`:
  - `only_live_mode_samples_and_opening_the_panel_points_the_bars`: the
    press points and samples at once, the next frame samples for flag 1,
    and a frame that finds the panel open without a press does neither;
  - `opening_the_panel_samples_before_the_frame_and_a_new_selection_after`;
  - `a_press_outside_live_mode_does_nothing`.
- `game::tests::the_interface_runs_two_samples_a_full_pass_and_none_under_a_pie_menu`
  uses the open pack at normal speed. It checks:
  - a full pass adds two samples;
  - the Needs button, pressed from the Job panel, samples at once;
  - two passes under a menu add none;
  - the first pass after the menu takes every period since;
  - once the lot has run until an arrow lights:
    - a still frame keeps the arrows;
    - a still frame with the strip closed hides them, and the next one
      shows them again;
    - after another Sim's selection, neither a still frame nor a frame
      under a menu shows any.
- The ratchet: the scenes and floors above, with the recorded inputs and
  the menu.

## Residuals

- **The pie menu's loop.** Decision 4 is measured. Under it, `pie-open-a`
  still differs on three needs:
  - the original shows one dark arrow on each;
  - ours shows two on one need and none on the other two, whose bars
    settled under the menu.

  The cause is the order of the samples before the press. A trend of 0
  sets the bar to settle (`+0xdd`), and that flag is cleared only when
  the bar stops drawing. Our two samples in a pass gave 0 then −1 where
  the original's did not.
- **Legs without recorded frames.** Lot 96 and the scene home after the
  portal run no interface passes. The default schedule would gain on lot
  96 (up to +0.04 panel) but lose 0.03 on the home scene. The home
  scene's Help System question was answered in real time, so its passes
  are unknown.
- **The pets' bar set.** The original keeps a second set at `+0x134`,
  pointed the same way. Ours keeps one. `pet-dog-near-1` now matches.
  `pet-dog-near-3` still differs on one need with a full row of arrows
  (five lit), and on one more by a fade step.
- **Co-op snapshot restores** keep the live panel's histories and bars,
  as they did before this change. If a restored world reuses an object
  number, a trend can carry across the restore. Clearing them on every
  restore would also clear them on every routine snapshot a peer takes.
- **The press's clock.** The Needs press samples on the interface's
  clock as the last frame left it. Whether the original's press comes
  after that pass's tick of the clock (`0x5d5e49`) was not traced. The
  press's fades start up to one frame's step earlier in ours if it does.
- **One arrow off.** `night-interior-1` (one need) and
  `panel-needs-exact` (two needs) still differ by one slot or one fade
  step.
- **The need bars' end pixels** on `panel-needs-exact`, and the source
  of `POINT_RIGHT`, were not taken up. Neither was trivial.
- **Real-time play.** In play, the presentation clock follows the wall
  clock, so the interface's clock moves with it as in the original. A
  frame slower than 2000 ms is clamped the same way. Nothing here
  checks play against a real-time capture.

## Roadmap

- The parity wave's arrows item is ported for the recorded legs: the
  panels with frames draw arrows from the original's clock and its
  order of samples. 41 of the 136 needs the scorer reads still differ,
  as listed under Residuals.
- The Scenario 4 record's clock residual is closed: ours writes the
  minute of the last update, as the original does.
- Next: the pets' second bar set, the pie menu's loop (to replace the
  measured hold), and frame schedules for lot 96 and the home leg after
  the portal.
