# sims-render: no pan lockout, and a cutaway change patches a scroll

*Decided 2026-12-10.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-render/src/cache.rs` (the pan-miss deferral removed; a
    scroll whose cutaway mask changed is patched)
  - `crates/sims-render/src/scene/patch.rs` (`LotCommands`, `Before`)
  - `crates/sims-render/src/scene/scroll.rs`, `crates/sims-render/src/scene.rs`
  - tests: `crates/sims-render/tests/integration/lot_cache_parity/{scroll.rs,
    partial_restore.rs}`, `crates/sims-game/src/game/tests/scroll_redraw.rs`
  - this ADR

No other crate changes. No new `unsafe`. Pixels, depth, IDs, pen, drawn
rectangles, `Stats` and `Game::under` stay bit for bit what an uncached
pass gives.

## The bug: a pan locked the cache out

Panning the paused lot scrolled the cached surface
([the scroll ADR](20261210-scroll-blit-and-pan-perf.md)). Unpaused Live
Mode is different. The clock moves objects, so some frames miss (the
cached objects no longer match). In Cutaway, the mask follows the view,
so a scroll that changed it missed as well.

The miss path still had the deferral from before scrolling existed. After
two consecutive misses at a moving origin (`pan_miss_streak >= 2`), it
skipped the snapshots and dropped `entry`, `env` and `others`, to save
copying the surface while the camera moved. Without `entry`, the next
pan frame had nothing to scroll from, so it missed too, and so on. Every
frame was a full repaint (about 7 ms of CPU at 1024×768, spread over the
band threads) until the camera stood still for a frame. An edge-scroll
never stands still. With a held arrow key on top it never does either.

That is the 70–75% of a core seen while edge-scrolling. In the headless
census below, 476 of 480 frames of a 1024×768 Near Cutaway edge pan were these
deferred misses. Live, at 1728×1080, main used 51–59% of a core at
51–72 frames a second, on a machine with load average 40–170.

## What changed

1. **Every cacheable miss keeps its surface.** The deferral,
   `pan_miss_streak`, `last_origin` and `spare_env` are gone. A miss
   snapshots Tier 2 (and Tier 1) as at rest, so the next pan frame
   scrolls from it. The snapshot is one copy of the surface, far less
   than the repaints the deferral caused. `spare_entry` still recycles
   the retired surface's buffer.
2. **A cutaway that changes under a scroll patches it.** When everything
   but the origin and the cutaway mask matches, the surface scrolls with
   its own (old) mask, which keeps the scroll exact. Then it is patched
   to the new mask. `paint_lot_scrolled` now returns the whole frame's
   commands (`LotCommands`). `paint_lot_patched` takes `Before::All` to
   diff them against the new mask's commands: the whole frame, since the
   mask cuts level 1's walls, which Tier 1 holds. The usual highlight
   patch keeps `Before::Tail`, the commands after Tier 1. The patch
   repaints the footprints of the commands that differ, as for
   highlights ([the highlight ADR](20261210-highlight-hud-and-sound-wake-perf.md)).
   It is exact for the same reason: a command's pixels depend only on
   the command and on the pixels drawn before it.

A frame whose objects changed still misses. Patching that during a
scroll would mean scrolling with the old objects, which the scroll
draws from the world, and translating their commands. That is left as a
follow-up. After this change, those misses are 1–17% of pan frames.

## Benchmarks

House05, Complete Collection, release, unpaused Live Mode. The pointer
rests 10 pixels inside the right edge at a third of the height. Each
frame, at 120 Hz: `hover`, `advance(8_333)`, `edge_scroll(8_333)`. The
"oscillate" pattern also jumps 64 pixels back every tenth frame, like a
held Left Arrow. That is +64 against about −5 a frame. 480 frames per
case. CPU is `user + sys` of the whole process divided by frames, so it
includes the band threads. The census is an ignored test that was not
kept. Its source and logs are in the scratch directory.

Runs alternated main (`e77e918b4`, with the census added) and this
branch, two rounds each. Each cell gives the two rounds' CPU in ms per
frame and the full misses out of 480 frames. Far zoom is omitted: there
the scroll limits hold the camera and nothing changed.

| case | main CPU | now CPU | main misses | now misses |
|---|---|---|---|---|
| 1024×768 Medium Up edge | 1.04 / 1.23 | 1.27 / 1.31 | 18 | 18 |
| 1024×768 Medium Up oscillate | 2.63 / 2.98 | 2.65 / 3.00 | 67 | 67 |
| 1024×768 Medium Cutaway edge | 4.85 / 4.48 | 1.77 / 1.87 | 262 | 48 |
| 1024×768 Medium Cutaway oscillate | 5.77 / 5.00 | 2.83 / 2.81 | 215 | 18 |
| 1024×768 Near Up edge | 2.27 / 2.33 | 2.42 / 2.58 | 69 | 66 |
| 1024×768 Near Up oscillate | 3.54 / 3.27 | 3.17 / 3.29 | 105 | 80 |
| 1024×768 Near Cutaway edge | 7.35 / 6.54 | 1.88 / 1.88 | 477 | 25 |
| 1024×768 Near Cutaway oscillate | 3.79 / 3.48 | 2.71 / 2.38 | 121 | 17 |
| 1728×1117 Medium Up edge | 1.52 / 1.52 | 1.35 / 1.73 | 6 | 6 |
| 1728×1117 Medium Up oscillate | 2.96 / 2.67 | 3.02 / 3.25 | 15 | 15 |
| 1728×1117 Medium Cutaway edge | 5.96 / 4.96 | 1.44 / 1.62 | 165 | 5 |
| 1728×1117 Medium Cutaway oscillate | 12.13 / 10.77 | 3.27 / 3.46 | 314 | 15 |
| 1728×1117 Near Up edge | 2.46 / 2.27 | 2.40 / 2.21 | 15 | 15 |
| 1728×1117 Near Up oscillate | 8.71 / 11.02 | 3.46 / 3.60 | 317 | 16 |
| 1728×1117 Near Cutaway edge | 6.54 / 8.40 | 2.69 / 2.63 | 359 | 16 |
| 1728×1117 Near Cutaway oscillate | 13.42 / 12.65 | 3.92 / 3.87 | 373 | 15 |

At 120 frames a second, 1728×1117 Near Cutaway oscillating was 152–161%
of a core on main and is 46–47% now. The Walls Up cases without the
lockout are unchanged, within noise.

The machine was shared, with load average 75–105 during these runs.
Single runs vary by about ±20%. The differences in the Cutaway and
lockout cases are far larger than that.

Live, with a temporary autopilot (1728×1080 window, Near zoom, Cutaway,
oscillating, 8 s per run, two runs each). "main" here is this branch's
build with main's deferral and its miss on a changed mask switched back
on by a temporary toggle:

| | main | now |
|---|---|---|
| CPU, % of a core | 58.6, 51.1 | 42.9, 37.5 |
| frames / s | 51–72 | 73–80 |
| `Game::render`, ms wall | 3.0–8.5 | 2.0–2.8 |
| full misses / 2 s | 40–87 (mostly the lockout's) | 10–20 |

At 1024×768 both builds stayed near 25–36% of a core. The lockout costs
more the bigger the window.

## Profiling after the fix

samply at 4 kHz for 12 s on the live game, with the same setup, from
the fifth to the fourteenth second. These
are shares of the process's CPU while panning:

- `Game::render` on the main thread: 37%. Of that, the scroll's repaint
  is 11%, the copy of the surface to the frame canvas 5%, and the HUD
  7%. The HUD is in `sims-ui`, outside this change.
- Band workers rasterizing (grass blades in the exposed strips most):
  about 13%.
- Rayon workers spinning before they sleep (`swtch_pri` under
  `wait_until_cold`): 12.6%.
- `MetalPresenter::present`: 19%. Of that, `replaceRegion` is 10.4%
  (about 0.5 ms a frame for 7.5 MB), and the wait for the GPU 5.7%,
  which is blocked time that the profiler attributes on wake-up.
- Sound mixing 3%, simulation ticks 1.5%.

## Evaluated and discarded

- **Skipping the Tier-1 snapshot on a miss at a moved origin** (Tier 1
  is keyed by origin, so a pan rarely reuses it). It was 10–35% better
  while the lockout's misses remained. Once misses became rare, it was
  within noise (±10%, either sign). Discarded.
- **Fewer band threads for small repaint rectangles** (one band per
  64 K or 256 K pixels, to cut the rayon spin). In four interleaved
  rounds with an 8 ms gap between frames, as live frames have, the
  results overlapped within noise. Discarded.
- **Presenter: ring textures or not waiting.** The wait is blocked, not
  CPU, and it keeps the texture free to write and a failed frame
  retried. **Zero-copy:** a scroll changes every lot pixel, so damage
  cannot shrink the upload. Sharing the canvas's memory with the GPU
  needs a page-aligned canvas allocation in `sims-render`, which means
  new `unsafe` outside `metal.rs`. The copy is 0.5 ms a frame.
  Unchanged.
- **Capping interactive panning.** `RedrawPacer` has no bug. Key events
  and edge-scroll go through `changed()` and then
  `should_request_redraw`, which waits for `last_present +
  display_interval` and keeps one request in flight. `request_immediate`
  is only for resize, scale, occlusion and resume. Live, renders per
  second equaled presents per second and never exceeded about 80 on the
  120 Hz display, held key plus edge-scroll included. Not capped.

## Tests

- `lot_cache_parity/scroll.rs`:
  - `a_step_after_consecutive_pan_misses_scrolls_at_once`: three rounds
    of four jumps that miss, then 5-pixel steps. The first step scrolls
    (Walls Up) or scrolls and patches (Cutaway).
  - `an_oscillating_edge_pan_scrolls_or_patches_every_frame`: +64/−5
    at Medium and Near, Walls Up and Cutaway, with the pointer sweeping
    the cutaway. No frame after the first misses, and the cutaway
    patches.
  - `a_cutaway_that_changes_under_the_pan_patches_the_scrolled_surface`
    (was `…repaints_and_seeds_again`).
  - `a_remasked_scroll_keeps_its_depth_and_restores_partly`: after a
    scroll patched to a new mask, the cache serves the frame's lot
    depth, and a same-origin redraw with a `DirtyRestore` restores
    partly and matches an uncached pass. Added from review.
  - Every frame of each is checked bit for bit against an uncached
    pass. The shared helper also checks the cache's lot depth after a
    Patch, not only after a Scroll.

  The first three fail on main.
- `partial_restore.rs`: each pan miss keeps its surface (its lot depth
  is the frame's), and the frame after them hits Tier 2.
- `scroll_redraw.rs`:
  `an_unpaused_live_edge_pan_scrolls_frames_and_picks_as_uncached`.
  Unpaused Live Mode, Near zoom, edge pan alone and oscillating, Walls Up
  and Cutaway, 40 frames each, against a game whose lot passes are
  painted whole. It checks color, depth, IDs, `lot_depth_slice`, the
  pointed object and `Game::under` at seven points. 36–39 of every 40
  frames scroll or patch.

## What would reopen this

- Misses from objects that the clock moves during a pan, if a profile
  shows them mattering: scroll with the old objects, then patch.
- The rayon spin (about 13% of panning CPU), if a pool that sleeps
  sooner can be had without slowing full repaints.
