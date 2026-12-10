# sims-render: the lot cache scrolls its surface on a pan

*Decided 2026-12-10.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-render/src/cache.rs` (`CacheHit::Scroll`, the phase-keyed
    scroll sources)
  - `crates/sims-render/src/scene/scroll.rs` (new: the repaint)
  - `crates/sims-render/src/scene/{painter.rs, painting.rs, entry.rs,
    floors.rs, walls.rs, bands.rs}`, `crates/sims-render/src/scene.rs`
  - `crates/sims-render/src/canvas.rs`,
    `crates/sims-render/src/canvas/{band.rs, band_sprites.rs, surface.rs}`
    (column windows, `split_bands_in`, `clear_rect`, `scroll_pixels`)
  - `crates/sims-render/src/depth.rs` (`Depth::flat_correction_of`)
  - tests: `crates/sims-render/src/canvas/tests.rs`,
    `crates/sims-render/src/scene/tests/scroll.rs`,
    `crates/sims-render/tests/integration/lot_cache_parity/scroll.rs`,
    `crates/sims-game/src/game/tests/scroll_redraw.rs`, and the ignored
    benchmarks `bench_lot_cache_pan` and `bench_pan_scroll_game_render`
  - this ADR

No other crate changes. No new `unsafe`. Pixels, depth, IDs, pen, drawn
rectangles and `Stats` stay bit for bit what an uncached pass draws.

## What changed

A pan used to miss the Tier-2 surface on every frame. Each frame painted
the whole `Pass::Lot` again, and snapshots were deferred while the camera
moved. Now, when the only difference from the cached surface is the
camera origin, and the shift exposes at most half the frame
(`worth_scrolling`), `LotCache` takes a new hit, `CacheHit::Scroll`:

1. It moves the cached color, depth and IDs in place by the shift
   (`Canvas::scroll_pixels`, row `copy_within`, no allocation).
2. It generates the whole frame's commands as a full pass does. That
   gives the exact `Stats`, drawn rectangles and pen, and the commands
   never read pixels.
3. It rasterizes the commands only inside the rectangles that the move
   cannot carry, each cleared first. Rasterizing is per pixel in command
   order, so clearing a rectangle and drawing every command inside it is
   exact. Bands take a column window (`CanvasBand::x_lo`/`x_hi`) that
   every blitter clamps to. Grass columns outside the window are culled
   before they are walked.

`entry` stays current, so `last_lot_depth` serves the frame and
`Game::draw` does not clone the depth. `DirtyRestore` partial restores
work after a scroll.

### What a move cannot carry

Almost everything the lot pass draws sits where it does relative to the
camera origin. The exceptions:

- **The exposed strips.**
- **The viewport's bottom clip.** Floors, grass and the grid stop at
  `clip_bottom`; walls and objects at the canvas's bottom. The rows
  `[min(cb, cb+dy), max(cb, cb+dy))` are repainted.
- **Grass cut off at the canvas top or the clip.** A cut column dithers
  from where it is cut (`0x49da59`). `ViewDependence` records how far
  cut columns reach in both frames, from the actual columns of edge tiles
  only.
- **Wall row-buffer leftovers.** Which pixels a wall takes from the walls
  decoded before it depends on which walls and rows are in view. When the
  two frames' leftovers differ where the moved pixels land, every
  leftover's box is repainted.
- **Grass dither parity.** It is absolute: `(y + height + row) & 1`. Any
  odd vertical shift flips every grass pixel, which is faithful to the
  original.
- **Flat trims' depth fix-up** (`Depth::flat`). It depends on the
  origin's absolute row and takes about two values.

The last two are not repainted. Instead the cache keeps scroll sources
keyed by *phase* (`scroll_phase`: origin-row parity, flat correction), and
a scroll only moves a surface of the new frame's phase. `LotCache::others`
holds up to three surfaces of other phases beside `entry`. A frame whose
phase has no source misses once and seeds one. That repaint keeps its
snapshot even mid-pan, and the old surface moves into `others`. Any other
miss drops `others`.

**Memory:** up to four Tier-2 surfaces. At 1728×1117 that is about 15 MB
each (8 bytes a pixel).

A cutaway mask depends on the origin, so a scroll in Cutaway always
recomputes it. If the mask changed, the frame misses and re-seeds.

Edge cases fixed in review:

- A restored surface (Scroll, Full and Environment hits) stops censor
  depth tracking, as the uncached path's `Canvas::clear` does.
- A canvas wider or taller than `i16::MAX` never scrolls, because the
  grid's 16.16 rasterizer wraps past that. It repaints whole.
- The clip rows saturate at the end of the `i32` range.
- Coming back to a kept origin from `others` restores the whole surface,
  never a `DirtyRestore` partial one, because the canvas holds the other
  origin's pass.

## Benchmarks

House05, Complete Collection, release, `RenderOptions::default()`.
Each size runs every zoom × Walls Up/Cutaway/Down × seven 120-frame pan
patterns: (+10,+6), (−14,+4), (+16,0), (0,−12), a diagonal, rapid uneven
steps, and jumps too far to scroll. Each pattern reverses every 30
frames. `bench_lot_cache_pan` times `LotCache` alone and
`bench_pan_scroll_game_render` times `Game::render()` in paused Live
Mode.

Runs alternated main (`2953b68d2`) and this branch, two rounds each, on a
shared machine (load average 50–60).

**Wall-clock medians** understate the gain: main's full repaint spreads
over up to eight band threads. Medians are ms per frame for rounds 1 / 2:

| | 1024×768 main | 1024×768 now | 1728×1117 main | 1728×1117 now |
|---|---|---|---|---|
| `LotCache` | 2.77 / 2.67 | 0.90 / 0.93 | 4.54 / 5.38 | 1.49 / 2.00 |
| `Game::render` | 5.09 / 2.50 | 2.00 / 2.07 | 5.49 / 4.29 | 2.85 / 2.61 |

At Far zoom on 1728×1117, the scroll limits hold the camera, so most of
those frames are same-origin hits on both branches.

**CPU time per frame** is `user + sys` of the whole benchmark process,
including House05's load, divided by the frames drawn:

| | main | now | main % of a core, 60 / 120 Hz | now % of a core, 60 / 120 Hz |
|---|---|---|---|---|
| `LotCache` (15,120 draws) | 9.3–10.5 ms | 1.84–1.96 ms | 56–63% / 111–126% | 11–12% / 22–24% |
| `Game::render` (15,372 renders) | 8.7–9.2 ms | 2.8–2.9 ms | 52–55% / 105–111% | 17–18% / 34–35% |

## The second draw in `Game::render` (audited, kept)

`Game::render` draws again when `follow()` reports that a pie listing may
have changed the lot, or when the pointed object changed. Both change
pixels: the listing runs check trees, and the pointed object draws
through the pointer palette. Right-drag panning clears the pointer, so
it never redraws. In `scroll_redraw.rs`, with the pointer resting over
House05 during 72 pan frames, the frame was drawn twice 27 times. Every
one of those draws followed an object passing under the pointer. None
was redundant, so none is removed.

The second draw of such a frame misses Tier 2, because the highlights
changed, and Tier 1, because the environment's origin is stale. So it
pays a full repaint. Repainting only the objects whose highlight changed
would make it cheap. That needs per-object extents from the command list
and is left as a follow-up.

## Profiling (kept as-is)

samply was run on `bench_pan_scroll_game_render` with this branch. Of
active samples:

- `memmove` was 27%: the in-place scroll at 14% and the copy to the
  frame canvas at 9%. Both are one pass over the surface each, the
  minimum for a cache plus a separate frame canvas.
- Grass blades in the exposed strips were 19%. That is inherent work,
  already culled to the window by column.
- The HUD frame was 9–13%. It redraws because the lot copy covers the
  panel. That is in `sims-ui`, outside this change.
- `Assets::definition_ref` (4%) and `objects_match` (1.4%) were
  small.

No further change met the bar of simple, exact and meaningful.
`MetalPresenter` upload is not exercised headless.

## What would reopen this

- A view-dependent effect that `ViewDependence`, the phase and the
  clip rows do not cover. The parity tests in
  `lot_cache_parity/scroll.rs` sweep every zoom, rotation, level and
  walls mode, viewports shorter than the canvas, night lamps, the floor
  grid, cutaway changes, partial restores and a wide scroll over wall
  leftovers. Each repaint rule was checked by removing it and seeing a
  test fail.
- Memory pressure from the four surfaces at large window sizes.
