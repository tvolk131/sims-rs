# Community lot controls, pie labels, and need trends

*Decided 2026-11-29.*

## Community visits

The HUD already receives the lot's zoning in `Snapshot::residential`. During
a community visit, Buy and Build use the fourth cell of their existing button
art. The disabled buttons still consume pointer hits and emit no mode command
or refusal sound. A community lot opened for editing retains both buttons.
The layout reads the same budget-mode flag that controls the funds display
and Live button. This change applies to the HUD buttons. The keyboard mode
dispatch keeps its existing behavior.

The comparison masks show zero differences in the Buy rectangle on all
three community frames. The Build rectangle has zero differences on the
first two frames and five at its top-left corner on the last frame. The
re-pin raised the frame and panel floors on all three scenes.

## Pie labels

Draw the label text twice inside its existing padding. Draw the dark blue
used for family-bin text shadows one pixel right and down, then draw the
foreground. The shadow is the same for normal, hovered, and pressed entries
and for submenu titles. The frame clips both passes at its edges. Label
measurement and hit rectangles stay the same.

## Still-frame needs

The [need history decision](20261124-ui-wave4-trend-arrows-and-lot-card.md)
ties sampling to the presentation clock and selection changes. A fresh
panel can sample at 0 ms. Its first sample establishes a baseline, and a
later changed sample activates the arrows. At the activation instant the
slots are blue, then fade toward their trend color. The first 500 ms fade
and the following darkening fade make the pixels depend on when the panel
was sampled and drawn.

The screenshot ratchet advances simulation through `Game::run` and draws
still frames without a presentation clock. It supplies no earlier HUD
samples or fade phase. The starting clock used by the recorded trip seeds
the simulation streams. It gives no timing for the HUD frames. Differences
at the left-pointing arrow coordinates cover 62, 18, and 62 pixels on the
three community frames in order, and 45 on the return-home frame. The eight
earlier scenes have the strip closed. One fixed arrow overlay would have
different effects across these captures.

Keep trend rendering on timed frames and revisit the still-frame case if a
replay can supply the presentation times, selections, and motive samples
before the capture. The unit test now exercises initialization at 0 ms and
checks the first arrow frame as well as the later fade color.
