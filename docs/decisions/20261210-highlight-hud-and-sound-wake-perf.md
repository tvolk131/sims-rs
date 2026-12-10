# Highlight patches, the HUD during pans, and the sound thread's wake

*Decided 2026-12-10.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-render/src/cache.rs` (`CacheHit::Patch`, `Entry::tail`)
  - `crates/sims-render/src/scene/patch.rs` (new: the patch)
  - `crates/sims-render/src/scene/{commands.rs, painter.rs, painting.rs,
    scroll.rs, bands.rs}`, `crates/sims-render/src/scene.rs`
  - `crates/sims-game/src/output.rs` (the sound thread)
  - tests: `crates/sims-render/tests/integration/lot_cache_parity/
    {highlights.rs (new), follows.rs, partial_restore.rs, scroll.rs}`,
    `crates/sims-game/src/game/tests/scroll_redraw.rs`, the `output.rs`
    unit tests, and the ignored benchmark `bench_pan_hover_game_render`
    in `crates/sims-game/tests/integration/perf_part4.rs`
  - this ADR

No other crate changes. No new `unsafe`. Pixels, depth, IDs, drawn
rectangles, `Stats`, `Game::under()` picks and the audio digest
(`3523e9c4872cc158`) stay bit for bit what they were.

There were three targets. The first and third are kept. The second was
measured and dropped.

## 1. Kept: a highlight change patches the cached lot pass

### What changed

When an object passes under a resting pointer, `Game::render` draws the
frame a second time (audited in
[the scroll ADR](20261210-scroll-blit-and-pan-perf.md)). That draw used to
miss Tier 2 because the highlights changed. It also missed Tier 1, whose
environment origin was stale after a pan, so it paid a full repaint.

Now `LotCache` keeps, with each Tier-2 surface, the draw commands the
pass generated after level 1's environment (`LotTail`). When a frame
differs from the cached surface only in its marks (which objects are
pointed or moving, `Highlights`, and which are held for a later pass), it
takes a new hit, `CacheHit::Patch`. If the camera also moved, it scrolls
first (`CacheHit::Scroll`, with the old marks), then patches.

`paint_lot_patched`:

1. Generates the new frame's commands as a full pass does. That gives
   the exact `Stats`, `ViewDependence` and drawn rectangles. The
   commands never read pixels.
2. Finds one longest common subsequence of the old and new tails
   (common head and tail trimmed, then a Myers diff bounded at 2,048
   edits; past that, the whole middle counts as changed).
3. Takes the footprint rectangle of every command outside it, from
   both frames. A footprint is the command's rows and, for sprites, its
   columns: the image width at its x, cut to a depth sprite's column
   window. An unresolved sprite or any other kind spans the full width.
4. Clears the tidied rectangles to the background and rasterizes every
   command inside them (`flush_into`, as the scroll repaint does).

**Why this is exact:** rasterizing is per pixel and in command order, and
a command's pixels depend only on the command and on what earlier
commands left at that pixel. A pixel that no command outside the common
subsequence reaches sees the same commands in the same order in both
frames, so it is unchanged. Every other pixel is drawn again from the
background up. Level 1's environment commands are not compared:
Tier 1 keys them without the marks, so they are the same in both frames.

`last_restore_was_partial` stays false after a patch. The patch stands
in for a Miss, which is a full-view redraw, and censor ordering depends
on that. A `DirtyRestore` partial restore after a patch copies the
patched rectangles together with its dirty ones.

**Memory:** the tail is the level-1 objects and the levels above. In the
parity sweep it was 8 to 234 commands, at 200 bytes each: at most about
47 KB per kept surface, beside the 15 MB surface itself.

### Parity

- `lot_cache_parity/highlights.rs` (new) checks a patched cache against
  a fresh cache and against the uncached path, color, depth and IDs:
  - every zoom × rotation × walls mode × level;
  - stacked and overlapping (slotted) objects with person and HUD dirty
    rectangles, so patches meet `DirtyRestore` partial restores;
  - a Buy preview under the pointer;
  - a pan under a still pointer, so a scroll and a patch share a frame.
- `follows.rs`, `partial_restore.rs` and `scroll.rs` now expect
  `CacheHit::Patch` where they expected a repaint.
- `scroll_redraw.rs` adds a `Game` test: 90 pan frames over three views
  (Far Walls Up; Medium turned, Walls Down; Near Cutaway) with the
  pointer resting over the lot and the clock running. Each frame's
  color, depth, IDs, lot depth, probe picks and `under(pointer)` match
  a game whose lot cache is invalidated before every draw.
- A mutation check: patching without the old frame's rectangles fails
  all four new parity tests.
- The diff is unit-tested against a dynamic-programming LCS on 4,000
  random cases, and with an edit bound of 1.

### Benchmark

`bench_pan_hover_game_render` (new) is `bench_pan_scroll_game_render`
with the pointer resting over the lot, above the panel, and the clock
running. It times `Game::render()` in House05 (Complete Collection,
release) at every zoom × Walls Up/Cutaway/Down × seven 120-frame pan
patterns, at 1024×768 and 1728×1117: 15,120 frames. It also reports
the 4,043 frames (27%) after which another object is under the pointer.
Those are the frames drawn twice.

Base is `393827f4e`. Runs alternated base and this branch, three rounds
each. One round of each was disturbed by other load (every number about
40–60% higher), so the table shows the two clean rounds. Times are in ms
per frame:

| | base mean | now mean | base median | now median | base p95 | now p95 |
|---|---|---|---|---|---|---|
| pointer moved, 1024×768 | 4.38 / 4.29 | 3.83 / 3.87 | 4.09 / 4.12 | 3.60 / 3.61 | 7.85 / 7.25 | 6.65 / 7.40 |
| pointer moved, 1728×1117 | 6.99 / 6.79 | 5.81 / 5.82 | 6.70 / 6.42 | 5.54 / 5.58 | 11.70 / 11.15 | 9.74 / 9.50 |
| pointer moved, overall | 5.38 / 5.24 | 4.58 / 4.61 | 4.87 / 4.75 | 4.23 / 4.24 | 10.33 / 9.98 | 8.45 / 8.36 |
| all frames, overall | 3.57 / 3.44 | 3.28 / 3.28 | 3.27 / 3.14 | 3.11 / 3.12 | 7.76 / 7.45 | 6.64 / 6.76 |

The frames that draw twice are about 13% faster on average (about 15% at
1728×1117), and the overall p95 drops by about 1 ms. Whole-process CPU
(`user + sys`, including House05's load and the running clock) was
99.96 / 94.84 s on base and 84.49 / 87.53 s now.

Plain pans with no pointer (`bench_pan_scroll_game_render`, three
rounds each) do not change: overall mean 2.05 / 2.06 / 2.03 ms on base
and 2.05 / 2.07 / 1.99 ms now, CPU 39.8–40.4 s against 38.1–40.8 s.

Many first draws in hover pans still miss, as on base: the cutaway mask
moves with the view, and the clock changes objects. That is unchanged
here.

## 2. Dropped: avoiding the HUD's `Frame::draw` during pans

During a pan, the lot copy covers the panel, so the HUD's frame is
blended again every frame. A samply profile of
`bench_pan_scroll_game_render` (base) put `Frame::draw`'s own time at
about 0.25 ms and the whole `draw_for_lot` HUD step at about 0.37 ms, of
about 2.6 ms per render.

Three options were weighed:

- **Skip restoring the lot under the panel's opaque pixels.** Alone it
  saves nothing: the HUD draws over those pixels anyway, and the restore
  is a `memcpy` of the same rows.
- **Cache the HUD keyed by its visual state.** The key would have to
  cover the items and controls, balloon fades, blink timers, portraits
  and thumbnails, pie menus, tooltips, modals, tutorial markers, popups
  and the minimized panel. The panel's rounded and translucent edges and
  overhanging elements blend with the lot, which changes on every pan
  frame. So the cache would also need per-pixel opacity, masked lot
  restores and clipped replays, and `present_damage` would have to agree
  with all of it. That is a lot of new state for at most about 0.37 ms,
  and every missed key term is a stale-pixel bug. Not done.
- **A faster blit in `Frame::draw`:** take 8 pixels at a time, copying
  fully opaque runs and skipping fully clear runs, and blending the rest
  as today. It is exact by construction. A standalone benchmark of
  the blend loop on a 1728×180 panel-shaped frame measured
  0.23–0.30 ms per frame before and 0.17–0.22 ms after, with outliers.
  That saves about 0.03–0.06 ms of a 2.0 ms pan frame (2–3%). That is
  the same size as the pan benchmark's run-to-run spread on one branch
  (overall mean 2.03–2.06 ms on base). It could not be shown in the
  end-to-end benchmark, so it is not kept.

## 3. Kept: the sound thread waits on its channel

### What changed

The mixer thread used to keep the ring within one 64-frame block of
full. It slept 5 ms (`NAP`) whenever there was no room, so it woke about
155 times a second to render one or two blocks.

Now it fills the ring and then waits (`Pump`, `step`):

- **When full:** it waits on its input channel with `recv_timeout`. The
  timeout is how long the device takes to play the ring down to
  `LOW_WATER`, seven eighths full (about 163 ms ahead). The wait is at
  most about 23 ms.
- **When the wait ends** (`ran_down`): it fills whatever room there is.
  A device takes frames a chunk at a time, so the ring may still be a
  few frames above low water. An earlier draft waited again for those
  few frames, which made the thread spin on microsecond waits until the
  device's next chunk (on this machine, 512 frames at 48 kHz, every
  10.7 ms).
- **When an input arrives:** it wakes at once and **fills the ring
  before it hands the input to the mixer**. An input therefore lands a
  full ring ahead of the device, wherever the thread was in its waits.
  That is what a thread that kept the ring full plays, and the old
  polling thread matched it to within its 5 ms naps. Dropping `Output`
  closes the channel, which ends the thread at once.

The device callback is unchanged. It never blocks, allocates or locks.
`NAP` is still used, but only while `Output::start` waits for the first
fill.

### Review fixes (Sol)

The first version handed inputs to the mixer as they came, without
filling first. It used a ¾ low water and waited again after a timeout.
Review found two problems with it, using a clocked model of the real
mixer, ring and converter:

- **A short sound could vanish.** A `Play` at 8 ms and a `StopAll` at
  28 ms after a full ring both reached the mixer before its next
  render, so nothing played. Main played 448 frames.
- **A smaller margin.** The ring went as low as ¾ full, so a 160 ms
  stall of the thread ran the device dry where main did not.

Both are fixed, and `output.rs` tests drive `Pump` exactly as `mix`
does. They run on a microsecond clock against a 48 kHz device that takes
512-frame chunks:

- **Inputs at every phase of the waits.** `Play` and `StopAll` are sent
  20 ms apart, starting at 85 different points in the thread's waits.
  Each run must give a digest of every device frame equal to that of a
  thread that refills the ring after every chunk.
- **Wakes and margin.** Over 2 s without inputs, the thread wakes no
  more than about once per eighth of a ring played. The device never
  finds the ring below low water less one chunk. A 145 ms stall, started
  at 77 points with and without inputs, never runs the device dry.

Each test was mutation-checked:

- without the fill before an input, the first test fails;
- without `ran_down`, the second test fails on wakes;
- with the ¾ low water, the second test fails on the stall.

A real mixer thread also refills after being played down, takes inputs
while full, and ends as soon as its channel closes.

### Measured live

The game ran on House05 for 13 s, twice per build, alternating base and
this branch, under `samply record -r 4000`. Temporary counters (not
committed) reported every 2 s:

- the thread's waits;
- frames the callback found missing in the ring;
- the ring's lowest level.

| | base | now |
|---|---|---|
| sound thread wakes per second | 152–158 | 37–40 |
| sound thread CPU (samply thread CPU) | 4.62 / 4.83 ms/s | 2.70 / 3.11 ms/s |
| sound thread samples on CPU per second | 331 / 342 | 96 / 96 |
| device IO thread CPU | 2.11 / 2.07 ms/s | 2.44 / 2.64 ms/s |
| frames missing in the ring | 0 | 0 |
| lowest ring level | 3,803–4,033 frames (172–183 ms) | 3,345–3,569 frames (152–162 ms) |

The device's own IO thread ran a little higher in every run of this
branch, including the earlier draft's. That fits the callback reading
frames rendered in batches rather than just before it reads them, but
this was not proven. Counting both threads, the change saves about
1.3 ms of CPU a second and three quarters of the sound thread's wakes.

The audio digest from `sims-audio`'s `sample_bench` example is still
`3523e9c4872cc158`.

## What would reopen this

- **Patches:** a mark that changes pixels outside its own commands, or
  a command whose pixels depend on more than the command and the pixel.
  The parity tests above would catch either. So would a frame where the
  diff gives up (more than 2,048 edits), though it would still be exact,
  just slow.
- **HUD:** a profile where the panel's blend is a much larger share of
  a pan frame, for example a far wider window.
- **Sound:** an underrun report, for example a device with very large
  chunks, or a sound thread that stalls for more than about 150 ms.
  `LOW_WATER` trades about 20 ms of the ring's lowest level for three
  quarters fewer wakes.
