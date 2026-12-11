# sims-render: scoped band threads instead of rayon; boot overlaps Index-only loads

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-render/src/scene/bands.rs` (`band_pool` replaced by
    `draw_bands` on `std::thread::scope`, with its tests)
  - `crates/sims-render/src/scene/painter.rs` (`rasterize_bands` calls it)
  - `crates/sims-render/src/scene.rs`, `crates/sims-render/Cargo.toml`
    (the `rayon` dependency removed)
  - `Cargo.lock`: `rayon`, `rayon-core`, `crossbeam-deque`,
    `crossbeam-epoch` and `either` leave the lock file. Nothing else in
    the workspace used them.
  - `crates/sims-game/src/game/opening.rs` (`Game::open`: stage B starts
    inside stage A), with a test in
    `crates/sims-game/src/game/tests/open_errors.rs`
  - this ADR

No new `unsafe`. Pixels, depth, IDs, drawn rectangles, `Stats` and
`Game::under` stay bit for bit what they were. The band split, the band
count and the order each band draws its commands in are unchanged. Only
the threads that run the bands change.

## Why: rayon spun between frames

[The pan-lockout ADR](20261210-live-pan-lockout-and-120hz-perf.md) left
about 13% of the live process in rayon's idle loop. A rayon worker that
runs out of work does not sleep at once. It yields 32 times
(`swtch_pri`), then waits on a condition variable (`wait_until_cold`).
The painter splits a flush into bands only when the area drawn is large
and has many commands (`default_band_count`: at least 128 rows,
128×128 pixels and 32 commands). In practice that is the full repaints:
in the pan census below, every flush that split was one. So the pool
woke for a few frames a second, spun, and went back to sleep each time. Waking it cold was a
cascade of thread wake-ups on the critical path of the repaint.

A live samply capture (1728×1080 window, Near, Cutaway, unpaused,
panning back and forth; main and rayon): `swtch_pri` 5.6% self, and
`wait_until_cold` 26.6% inclusive. 9.8% of that is blocked time in
`cvwait`, which samply attributes on wake-up.

## What changed

1. **The bands are drawn on scoped threads (`draw_bands`).** The
   calling thread draws the first band. A scoped thread draws each of
   the others. No thread outlives the flush, so nothing spins or waits
   between flushes. The bands are disjoint rows of the canvas
   (`CanvasBand`, `chunks_mut`), and each draws every command in order,
   so the result does not depend on which thread draws which band. This
   is the same argument the rayon version relied on. A safe persistent
   pool over borrowed bands needs `unsafe` (the workspace forbids it) or
   a dependency. The one that was tried is below.

   The rayon path's fallbacks are kept. With one CPU, every band is drawn
   in order on the calling thread, as when rayon had no pool. This
   includes an explicit band count (`draw_lot_with_band_count`). A band
   whose thread cannot be started (`Builder::spawn_scoped` fails) is drawn
   by the calling thread, as when rayon could not build its pool. Each
   band sits behind its own uncontended `Mutex` so that it is still
   reachable after a failed start. Tests cover the serial path, the
   parallel path and failed starts. The band count is unchanged: the
   machine's parallelism, at most `MAX_BAND_WORKERS` (8), asked on every
   flush as before.
2. **`Game::open` starts stage B inside stage A.** Linking the program,
   loading the animations and loading the shared HUD tables need only
   the Index and the Catalog. These were waiting for all of stage A,
   whose longest loads are the ordered wardrobe and the avatar registry.
   They now start once the Index/Catalog worker has been joined and the
   main thread has finished its own stage A loads (base assets, icon
   frames, default name), while the stage A workers still running
   finish. They share the same `ArchivePool`. The person types need the
   avatar registry, so they still resolve on the main thread after the
   stage A joins, followed by the stage B joins. Stage B does not start
   if the Index, Catalog or base assets failed, as before: those errors
   are reported in the old order, with the same panic messages. The
   test `a_missing_base_asset_is_the_error_open_reports` opens a copy of
   the install without `GameData/floors.iff`.

## Measurements

Release builds, Complete Collection, on a machine shared with other
work (load average 15–75 throughout). Before and after runs are
interleaved, because the load moved a lot.

### Band threads

The scoped-thread numbers were taken before the fallbacks of item 1 were
added. Those add a `Builder` call (which `scope.spawn` makes anyway) and
one uncontended lock per band, per split flush. They were not measured
again.

**Full repaint, headless.** `lot_cache` is invalidated every frame, and
there is an 8 ms gap between frames, like a live frame. Back-to-back
frames hide both the spin and the cold wake. Median wall per repaint:

| canvas    | rayon (main) | scoped threads | `scoped_threadpool` |
|-----------|--------------|----------------|---------------------|
| 1024×768  | 8.2–10.9 ms  | 6.4–8.1 ms     | 8–11 ms             |
| 1728×1117 | 11–18 ms     | 9–12.5 ms      | 7–14.5 ms           |

CPU per repaint was the same within noise for all three. Back to back
(no gap) at load ~33: 1024×768 9–14 ms (rayon) vs 3.7–7.2 ms
(scoped), and 1728×1117 8.5–22 ms vs 7.4–10.5 ms. At load 17,
1024×768 took 2.11–2.25 ms on main vs 1.84–1.87 ms scoped. CPU per
frame was 5.6–6.5 ms vs 4.75–5.5 ms.

**Live.** The window is 1728×1080 (viewport 1728×867), Near, Cutaway,
unpaused, scrolling ±64 px every 10 ticks. It ran under a temporary
in-process autopilot, one window at a time, each reaped by PID. Three
interleaved rounds:

| build               | CPU (% of a core)  | frames/s           | CPU per frame |
|---------------------|--------------------|--------------------|---------------|
| rayon (main)        | 42.4 / 34.8 / 50.1 | 48.0 / 47.5 / 66.0 | ≈7.9 ms       |
| scoped threads      | 44.8 / 50.0 / 42.3 | 68.8 / 63.9 / 71.5 | ≈6.7 ms       |
| `scoped_threadpool` | 45.0 / 48.9 / 43.1 | 70.6 / 63.6 / 69.8 | ≈6.8 ms       |

Total CPU is about the same. The spin cost CPU, but most of the 13% was
sampled blocked time, which costs none. The frames delivered for that
CPU are about 15% more, because a repaint no longer waits on a cold
wake. samply on the scoped build: `swtch_pri` and `wait_until_cold` are
gone. Present (15–16%) and `rasterize_band` (~16%) lead, as before.

**Headless pan census** (240 frames, 8 ms gap, 1024×768 and 1728×1117,
Medium/Near, Up/Cutaway, edge and oscillating pans): CPU 3.2–5.5 ms and
wall 3.1–6.1 ms per frame, the same for all three builds within noise.
Only 0.06–0.28 flushes per frame split into bands, all of them full
repaints (0.79–1.93 Mpx). No scroll or patch strip qualified.

**Parity:** the `band_parity` integration test renders five views of
House05, plus House02 and House08, with 1, 4 and 8 bands. Colour,
depth, IDs and drawn rectangles match bit for bit. The full sims-render
and sims-game suites and the screenshot ratchet pass unchanged.

### Boot

`sims-game --png out.png --ticks 0`, whole process wall, warm cache.
The "before" binary is this branch with `opening.rs` as on main.
Interleaved:

| house   | runs | before median (p25–p75) | after median (p25–p75) | PNG       |
|---------|------|-------------------------|------------------------|-----------|
| default (House05) | 20 | 343 ms (339–354) | 304 ms (297–312) | identical |
| House07 | 14   | 375 ms (367–382)        | 334 ms (330–339)       | identical |
| default, final build | 24 | 325 ms (315–346) | 286 ms (278–306) | identical |

The last row is the build with stage B gated on the base assets (item
2). That is about 40 ms, or 11%, off a cold start. Instrumented before the
change, over 3 runs: stage A finished at 165–285 ms and stage B at
256–522 ms. Within stage B, the link took 77–164 ms and the animations
92–236 ms. Both could start right after the Index and Catalog, at
65–284 ms. The rest of the boot profile is outside this ADR's crates:
`sims_vm` library load 28%, `StringTable::parse` 14%, archive scans 10%,
the avatar registry 9%, wardrobe import 9%, malloc 30% self. Lot entry
from the store (`enter_lot`) is in `sims-vm`, also out of scope.

## Discarded

- **Keeping rayon.** It cost the measured spin and cold-wake latency,
  and no other code used it.
- **`scoped_threadpool` (a persistent pool that parks its workers).**
  The spin goes (`swtch_pri` 0.1%), but the cost moves to the hand-off
  (`semaphore_wait_trap` 11.1%, channel `recv` 6.9%). Live it matched
  scoped threads (table above), and wall per repaint was noisier. It
  adds a dependency, so the plain scope wins.
- **A serial threshold for small strips.** In the census only full
  repaints split into bands, at 0.06–0.28 per frame. Scroll and patch
  strips stayed under the existing threshold. The earlier ADR measured
  a lower threshold as noise. Nothing to win.
- **Caching the band count.** Reading `available_parallelism` once
  instead of on every flush saved nothing measurable. It would also
  stop the count from following a change in the process's CPU
  allowance, so it was dropped.
- **`Pass::People` (`People::draw_in_viewport`).** House05 (4 people)
  and House07 (3), 1024×768, Far/Medium/Near: render wall 0.62–0.99 ms
  per frame. People drawing is about 0.25–0.3 ms of that (21% of the
  main thread, with render at 63%). Inside it, the triangle rasterizer
  takes the time: the per-pixel edge evaluation is 16%, depth test and
  store ~24%, and float floors ~7%. Pose refresh is 2.6% and skinning
  0.7%. First-frame lazy loads (appearance index, suits, library) are
  ~4%, once. A faster rasterizer would have to keep every pixel and
  depth exact, to save at most a few tenths of a millisecond. Left as
  is.
