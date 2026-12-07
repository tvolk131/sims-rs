# 2026-12-07: The Roof view draws the floors shown, and a scroll stops at the lot's limits

## Problem

Two playtest bugs:

1. **A floating roof.** On a two-storey house such as the Goths', Roof on
   floor 1 drew every storey's roof, so the second storey's roof hung in the air
   over the open ground floor. `draw_roof_preview` drew both roof layers
   (`RoofPreviewConfig::level == None`). The house view itself draws only floors
   `1..=camera.level`.
2. **Scrolling off the lot.** `View::bound` only kept the origin within
   ±65,536 px. Ten seconds of arrow keys left the lot behind, and coming back
   took another ten seconds.

## What 1.91 does (`sims-image-00400000.bin`)

### The Roof view

View fields: `+0x18` is the floor shown, `+0x48` walls down, `+0x49` cutaway,
`+0x51` roof. Walls up is `+0x48 == 0 && +0x49 == 0`.

- **The buttons.** The Roof button is `0x53a34d` → `0x4cef10(8, 1)`. It stores
  the radio (`[panel + 0x48] = 8`) and marks the panel dirty (`[+0xc] |= 0x80`).
  The panel update applies it (`0x4ce5e5..0x4ce642`): for mode 8 it clears
  walls down (`0x4a814d(0)`) and cutaway (`0x4a817e(0)`) and sets the roof
  (`0x4b1459(1, 0)`). The Roof view is therefore walls up plus the roof flag.
  Walls Up/Cutaway/Down (modes 1/4/2) set their own wall flags and call
  `0x4b1459(0, 0)`, which clears the roof.
- **Floor buttons.** Floor Up/Down are `0x53a2e5`/`0x53a31e` →
  `0x4cee08(level, 0)` → `0x4a80c7(level, 0)`. They change `+0x18` only, so the
  Roof view stays on across a floor change. The floor does not change when Roof
  is turned on either.
- **The wall pass** (`0x4a88dd..0x4a892b`). For `L` in `1..=floor shown`:
  `L < floor` gives walls up (`0x54051c(0, L)`). For `L == floor`: roof gives
  walls up, walls down gives `0x54051c(1, L)`, cutaway gives
  `0x54059a(L, masks)`, and anything else gives walls up.
- **The draw loop** (`0x4ad286..0x4ad369`). It draws floors `1..=[view+0x18]`
  only (`0x54045b`, `0x4ad4bd`). Upper floors are never drawn from a lower one.
- **The roof pass** (`0x4ad39d..0x4ad47b`). It runs only when `+0x51` is set,
  for `i in 0..vtable[+0x38]()`. Vtable `0x668744+0x38` is `0x4a6e0d`, which
  returns `[view + 0x18]`, the floor shown. Each pass draws the house's roof
  layer `0x478fd7(i)` (`[house + 0x58 + 4 i]`, `i < 2`) with
  `0x56ea21(layer, i + 1, 0, 0)`. From floor 1, only the roof resting on
  floor 1 is drawn.
- **The Roof tool's presses.** A pitch preset (`0x529d87..0x529d99` →
  `0x56f0e9`, then `0x529db1` `0x4cef10(8, 0)`) turns the Roof view on, and
  so does a press on a listed pattern (`0x529e37..0x529e7e`). Choosing the
  Roof tool itself (`0x4cf0c9`) does not touch the radio. Only tools 8/9
  (Door/Window) leave Roof for walls up, which was already ported.

### The scroll limits

Every origin write goes through `0x4a81cc(x, y, …)`:
`x = (clamp(x, min_x, max_x) + 1) & !3` and `y = clamp(y, min_y, max_y)`. The
clamp takes `max` first, then `min`. The limits come from `0x4a9fa9`, already
ported as `game::scroll_limits` (in the original's origin, which is
`Camera::origin + pick::ORIGIN_COLUMN`). With `n` the lot size, `W`/`H` the
zoom's tile width/height, `F` the zoom's floor height and `view` the house
viewport:

```
span    = (n − 2)·W
x       = view_w < span ? [view_w − span/2 − W/2, span/2 + W] : [view_w/2, view_w/2]
max_y   = max over the diagonal (h_max << (zoom+1)) − (H/2)·step  +  2F
min_y   = view_h − 2H − (n − 2)·H − min over the diagonal ((H/2)·step − (h_min << (zoom+1)))
shift   = (min_rx − min_ry)·W/2 on x,  (min_rx + min_ry)·H/2 on y  (subtracted)
```

The arrow keys (`0x4a7888`: target clamped, then `(x + 1) & !3`), the edge
scroll (`0x4d5160` → `0x4a81cc`), centring on a point (`0x4a7777`: target
`origin + middle − point`, clamped) and zoom and rotation (`0x4a7996`) all
pass through it.

## Decision

- `RoofPreviewConfig::top_level` (sims-render) caps the automatic roof layers
  at the floor shown. `Game::roof_preview_config` sets it to
  `camera.level` for both the Roof view and the Roof tool's preview. From
  floor 1 on the Goths' house, Roof now shows the ground floor with its walls
  up, plus the single-storey wing's roof. From floor 2 it shows the whole
  house under both roofs. As in 1.91, the second storey is not drawn from
  floor 1, so neither is its roof.
- A Roof pitch press, or a press on a listed roof pattern, turns the Roof view
  on (`Game::set_roof_view(true)`). The Roof view stays on when leaving Build
  Mode, as the view flag does in 1.91.
- `Move::Scroll` (arrow keys, edge scroll, right-drag) is clamped by
  `View::clamp_origin` to `scroll_limits` for the house viewport, zoom and
  rotation. `Move::Centre` uses `centred_origin`, which is `0x4a7777` +
  `0x4a81cc` exactly. A scroll past the edge stops on the limit, a scroll back
  moves at once, and `Game::apply` returns false for a scroll that cannot move.
  Zoom and rotation were already clamped (`native_zoom_or_rotate`).

## Deliberate differences and residuals

- **No x alignment for scrolls.** Scrolls are not aligned with `(x + 1) & !3`.
  In 1.91 every origin is aligned. The port's opening origin and its edge
  scroll's sub-4-pixel steps are not, so aligning would move every
  in-bounds scroll, the ratchet scenes and the existing scroll tests. The limit
  itself matches.
- **Startup centring and `--view-centre` are not clamped.** They stay
  bit-exact. The Goths' opening view is inside the limits (tested).
- **A window resize does not clamp.** `View::resize` keeps the middle of the
  screen on the same lot point, which can leave the origin outside the new
  limits (a taller window raises `min_y` by the whole height change, and the
  origin moves by half). The next scroll clamps both axes, as `0x4a81cc` does,
  so a horizontal press can also move the view vertically then. No resize
  path calling `0x4a81cc` was found among its callers, and 1.91 runs at fixed
  screen sizes, so this is left as it is.
- **Arrow-key glide.** `0x4a7888` clamps the new target and queues a glide
  toward it, so a second quick press retargets from the glide's endpoint.
  The port applies each 64 px step at once. This difference is older than
  this change and is unchanged by it.
- **Centring starts from the original's origin.** `centred_origin` (also
  used by the Special Effect picture-in-picture) now adds
  `pick::ORIGIN_COLUMN` before computing `0x4a7777`'s target. Before, the
  alignment rounded a value one column left and could land 4 px short.
- **Follow-camera tracking.** The tracker objects (vtable `0x671e10`,
  `0x586e9a`, and `0x592a83`) clear the roof flag (`0x4b1459(0, 0)`) when
  they change floor or recentre a person who leaves the middle half of the
  view. This is not ported yet.
- **Roof tool preview.** The port still draws the roof preview whenever the Roof
  tool is chosen. 1.91 shows it only once the Roof view is on.

## Verification

- `sims-render`: `roof_preview_draws_the_roofs_of_the_floors_shown_only` uses a
  synthetic two-storey lot and all four rotations. From floor 1 only the ground
  roof is drawn, and none of the upper roof's own pixels. From floor 2 the
  result equals the uncapped draw.
- `sims-game` (`game/tests/roof_and_scroll_limits.rs`):
  - Scrolls of 50,000 px in four directions × three zooms × four rotations, on
    the open pack and the Goths' lot. Each stops on the limit, a repeat
    scroll does nothing, and a 64 px scroll back moves at once.
  - Scrolls inside the limits move by exactly their pixels. Centring clamps
    and aligns, and inside the limits it rounds the original's origin.
  - The Roof transitions: the floor stays, Floor Up/Down keep Roof, Home/End do
    nothing, a wall button leaves Roof, and pitch and pattern presses turn it on.
  - Goths, floor 1/2 × Down/Cutaway/Up/Roof. On floor 1 the Roof frame differs
    from the Walls Up frame only on floor 1's roof pixels, never on the upper
    roof's own pixels (more than 500 such pixels in frame; this fails without
    the fix). Floor 2's Roof frame draws the upper roof. With
    `SIMS_ROOF_SHOTS=<dir>` the eight frames are written as PNGs. They were
    checked by eye in `/tmp/roof-shots` and are not committed.
- The screenshot ratchet (`SIMS_RATCHET`): all 28 scenes match their pinned
  frame hashes.
