# Running scenes show the last frame before the shot, the pointed flower display and the viewer's help guard

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-game/tests/ratchet.txt` (six scenes' ticks and streams,
    one left-out box, the `tick` key's description)
  - `crates/sims-ui/src/hud.rs`, `crates/sims-game/src/hud.rs` and
    `crates/sims-viewer/src/hud.rs` (the help-press guard)
- **Track:** Game parity wave.
- **Follows:** three residuals:
  - `20261129-ratchet-scenario4-goth-night.md` left the pie menu's head
    scene at people 76.91% and the living room's floor at `panel-job`
    (frame 97.81%, the lowest frame score) unexplained;
  - `20261129-ratchet-scenario2-downtown.md` left the flower display on
    lot 26 (`downtown-post-outfit-sim`, objects 98.39%) brighter in the
    original;
  - `20261130-hud-job-balloons-and-floor-up.md` left the viewer's HUD
    without the expanded-Live help guard.

Public API changes: `sims_ui::hud::Controls::takes_help_press`. There
are no snapshot, store or save format changes.

## Decision 1: a running scene is pinned to the frame the screenshot shows

The captures that watch the draw guard (`0x6f0f48`, the frame watch,
set by the frame routine at `0x4d1b60`) show when the original drew the
lot. In the light capture mode it draws a frame every 30 updates, and a
screenshot taken with the clock running shows the last frame drawn
**before** the shot began, not any tick inside the shot. A frame drawn
during the shot does not reach it.

The six running scenes whose captures carry the frame watch are now
pinned to that frame's tick and streams. Four of the shots also span a
later watched frame; pinned there, each matches worse (`panel-job`
falls to frame 81.87%). The first lot 21 shot spans none, and at
`pie-open-a` the next frame (tick 116045) was drawn after the shot had
been written.

| Scene | Shot's ticks (original) | Frame tick, old → new | Frame | Surface | Objects | People | Panel |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `pie-open-a` | 116018–116045 | 116018 → 116015 | 99.08 → 99.13 | 99.35 | 97.74 → 97.88 | 76.91 → 94.05 | 99.25 |
| `panel-job` | 116955–116963 | 116955 → 116932 | 97.81 → 99.01 | 97.80 → 99.48 | 95.62 → 96.33 | 0.00 → 21.76 | 99.41 → 99.74 |
| `panel-house` | 117238–117240 | 117238 → 117209 | 98.51 → 98.88 | 98.92 → 99.07 | 95.31 → 96.32 | 0.00 → 99.79 | 99.91 → 99.99 |
| lot 21 near | 249068–249082 | 249068 → 249067 | 99.29 → 99.87 | 99.89 → 99.96 | 99.74 → 99.78 | 65.76 → 99.09 | 99.96 |
| lot 21 near, later | 249182–249191 | 249189 → 249160 | 98.53 → 99.79 | 99.34 → 99.93 | 99.61 → 99.81 | 34.90 → 99.61 | 98.95 → 99.51 |
| lot 5 after the return | 101275–101278 | 101275 → 101247 | 99.85 → 99.86 | 99.91 | 99.88 → 99.98 | – | 99.63 → 99.67 |

Most floors of these scenes rise and the rest stay; no floor of the 21
scenes falls.
Paused scenes keep their ticks.

The panel and the pie menu are not part of the lot's frame. The panel's
clock at lot 5 is still the shot's first update's (1:37 PM).

### The pie menu's head

With the frame tick right, the pie scene's people rise from 76.91% to
94.05%: the misses had been the people walking on behind the pie,
drawn 3 ticks late. The head (camera, scale, lighting, centre and
shading) needed no change; 40 of the 3,363 pixels in its box still
differ, on its outline and its glasses. What remains:

- a skill-progress bar the original draws above person 21, which is not
  ported;
- that person's pose and the plumb bob's spin frame (one pixel off),
  both of animation timing.

### The living room's floor at `panel-job`

The original was not brighter at 10:20 PM. Its frame was drawn at tick
116932, when the living room's lamp was still lit. The lamp goes dark
at tick 116945, and the room's light falls when the room is next
counted. Drawn at 116955, ours had already turned it off. At the frame
tick the floor and the lamp's pool match.

## Decision 2: the flower display on lot 26 was pointed

Ours draws the display in full light (its room's light is 1.0 in the
day, it gives no light of its own, and its master's word 69 is not 7).
The original draws it brighter than full light. 1,697 of its 1,969
differing pixels are exactly ours through the pointer's palette
(`0x49bbfe` with offset 0.09, `tint_pointed`), and 44 more are within
one step in RGB565. The original therefore drew it as the pointed
object.

`20261129-ratchet-scenario2-downtown.md` ruled the highlight out
because the recorded pointer never rests on the display. But the outfit
editor before the shot was closed by hand (its next arrow and OK). Those
moves are not in the recording, and neither is where the pointer stood
over the lot when the editor closed. The capture then moved the pointer
straight to the portrait (`251, 527`), on the panel, so it never picked
another object. The scene cannot point the display from its inputs. Its box (182, 244)–(233, 313) is left out. This follows
the ride at lot 96, left out for the same reason. Objects rise from
98.39% to 99.90%.

## Decision 3: the viewer takes help presses on the same terms

`Controls::takes_help_press` holds the rule #558 added to the game's
HUD: a help press counts only while the strip is expanded in Live mode.
Both the game's HUD and the viewer's now call it (the viewer through
its `takes_help`, with its own test). A press laid out before the strip
collapsed or the mode changed is refused in the viewer too.

## Residuals

- **The pie head's 40 pixels** on its outline and glasses (for one,
  (243, 316)). Not traced.
- **Captures without a frame watch.** Their running scenes keep the
  ticks they had. Each one's frame may be up to 29 updates before its
  shot.
- **Skill-progress bars** over people are not ported (`pie-open-a`).
- **Animation timing.** The plumb bob's spin frame and the fish tank's
  fish (`panel-job`, `pie-open-a`) differ by animation phase.
- **An ellipse over object 27** misses in every night scene of the test
  house (724 of 740 pixels). Not traced.
- **The original's lamp records.** Ours rebuilds them from the objects as
  they stand. Whether the original keeps a dark lamp's marks until the
  room is counted again is still not compared; the frame tick made it
  moot for `panel-job`.
- **The pointer's highlight** cannot be set from a recording that never
  put the pointer on the object.
