# sims-render: a pan patches the objects the clock moved, then scrolls

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-render/src/cache.rs` (`LotKey::wall_openings0`; a scroll
    whose objects changed is patched first)
  - `crates/sims-render/src/scene/patch.rs` (docs only)
  - tests: `crates/sims-render/tests/integration/lot_cache_parity/
    scroll/moving.rs` (new), `scroll.rs` (declares it)
  - this ADR

No other crate changes. No new `unsafe`. Pixels, depth, IDs, pen, drawn
rectangles, `Stats` and `Game::under` stay bit for bit what an uncached
pass gives.

## The remaining pan misses

After [the lockout ADR](20261210-live-pan-lockout-and-120hz-perf.md),
unpaused Live Mode still repainted a pan frame whole whenever the clock
had changed an object since the cached surface was drawn: moved it,
stepped its animation, or changed its place among a tile's objects. The
scroll draws the exposed strips from the world, and the world no longer
matched the surface, so `LotCache` took a full miss.

In the headless census below that was 6–16 of every 480 pan frames
(1.3–3.3%) on House05 and House07. Each of those frames cost 7–9 ms of
wall time at 1024×768 and 10–14 ms at 1728×1117. A scrolled frame costs
2–4 ms.

## What changed

When a frame would scroll but its objects differ from the cached
surface's, `LotCache` first patches the surface to the current objects
**where it stands**. It calls `paint_lot_patched` with the surface's own
camera, marks and cutaway mask, and `Before::Tail`, the diff that
highlight patches already use
([the highlight ADR](20261210-highlight-hud-and-sound-wake-perf.md)).
Then it updates the key's objects and hidden people. From there the frame
takes the existing path unchanged: the scroll, then the remask patch
and the marks patch if they apply. The hit is reported as
`CacheHit::Patch`.

It is exact because both steps already are, and neither needs the other
to be exact:

1. The patch turns the surface into the lot pass of the current world at
   the old camera. A command's pixels depend only on the command and on
   what the commands before it left, so only the footprints of commands
   outside the common subsequence can change. The patch repaints those.
2. The scroll moves the pass of one world from one origin to another,
   which is what it has always done.

The patch never translates commands or rectangles between cameras. An
object half off the canvas, two objects on one tile, a moved object
that changes a tile's drawing order, or a cutaway that moves on the
same frame are all handled by the patch alone, before the camera moves.

`Before::Tail` compares only the commands after level 1's environment.
The environment's commands must therefore be the same before and after.
Of the objects, the environment draws only their floor shadows (already
checked by `shadows_ok`) and their wall openings. `LotKey` now keeps the
level-1 openings it was drawn with (`wall_openings0`, as `EnvKey` already
does). A frame whose openings changed, such as a door that moved, still
misses.

The rest is unchanged. A frame that changes scroll phase, a jump too far
to scroll, a change of shadows, and a same-origin object change (Tier 1)
behave as before.

## Benchmarks

The census is a scratch ignored test in `sims-game`. It was not kept.
The test, its logs and the summary script are in this session's scratch
directory. House05 and House07, Complete Collection, release, unpaused
Live Mode, 480 frames per case. The pointer rests 10 pixels inside the
right edge. Each frame does `hover`, `advance(8_333)`, `edge_scroll(8_333)`
and an 8 ms sleep. "osc" also jumps 64 pixels every tenth frame. CPU is
the process's `user + sys` time (from `ps`) per frame, so it includes the
sim, the band threads and the rest of `Game::render`. Runs alternated main
(`abc8fb55f`) and this branch.

**Round A, both houses, two rounds each:** full misses per 480 frames.

| | main | this branch |
|---|---|---|
| House05, 16 cases | 8–16 | 0–1 (patches instead) |
| House07, 16 cases | 6–14 | 0–1 |
| mean CPU per frame, all 64 runs | 2.83 ms | 2.44 ms |

The one remaining miss appears only in the "edge" runs where the camera
reached its scroll limit and stood still for part of the run (those runs
also hit Tier 2 whole and Tier 1). It was not investigated further.

**Round B, House05, two rounds each:** wall time of `Game::render` by
what the cache did. "main miss" is the mean of the frames that missed on
main. "now patch" is the mean of all patched frames on this branch. In
Walls Up almost all of those are the new patches. In Cutaway they also
include remask patches.

| case | main miss frame, ms | now patch frame, ms | main / now CPU per frame, ms | main / now p99, ms |
|---|---|---|---|---|
| 1024×768 Medium Up osc | 6.76 / 7.86 | 8.66 / 3.41 | 3.31, 3.58 / 2.83, 2.33 | 7.11, 7.49 / 21.46, 4.69 |
| 1024×768 Near Up edge | 7.82 / 9.02 | 5.14 / 3.28 | 2.81, 3.10 / 2.77, 1.83 | 9.21, 9.82 / 17.55, 4.13 |
| 1024×768 Near Up osc | 7.64 / 9.31 | 7.22 / 3.86 | 2.81, 3.65 / 4.25, 2.56 | 9.11, 10.90 / 13.07, 7.92 |
| 1728×1117 Medium Up osc | 11.12 / 12.87 | 5.01 / 4.67 | 4.04, 4.92 / 3.73, 3.15 | 11.92, 14.94 / 7.75, 9.04 |
| 1728×1117 Near Up edge | 11.31 / 10.14 | 4.18 / 4.57 | 3.69, 4.17 / 2.69, 3.10 | 12.85, 10.37 / 6.84, 7.09 |
| 1728×1117 Near Up osc | 13.06 / 10.09 | 4.39 / 5.21 | 4.35, 4.54 / 3.02, 3.77 | 17.87, 10.78 / 9.97, 10.60 |
| 1728×1117 Near Cutaway osc | 9.78 / 9.41 | 6.17 / 6.91 | 4.96, 4.98 / 3.98, 4.21 | 11.66, 11.06 / 11.10, 13.69 |

Over all 32 House05 runs of round B, the mean CPU per frame went from
3.59 to 2.91 ms, wall from 3.29 to 2.93 ms, p95 from 6.20 to 5.99 ms and
p99 from 10.36 to 9.78 ms.

A patch-then-scroll frame costs about 3.3–5.2 ms where its miss cost
6.8–9.3 ms at 1024×768, and 4.2–7.5 ms where its miss cost 10–14 ms at
1728×1117. It generates the frame's commands twice (once at each
origin), so it costs more than a plain scroll (2–4 ms). The miss was a
whole repaint.

The machine was shared, with load average 30–160 during these runs. The
first branch round of round B ran under the heaviest load: its p99 cells
of 13–21 ms are that load, not the change. Per-frame means move by
±20% between rounds. The per-hit cost of the frames that changed, and
the miss counts, are far outside that noise. The overall gain is
modest, a few percent to about 15% of panning CPU, because these frames
were only 1–3% of pan frames. The code it takes is about 40 lines in
`LotCache` and composes two exact primitives, so it is kept.

## Tests

- `lot_cache_parity/scroll/moving.rs`:
  - `objects_that_move_under_a_pan_patch_the_scrolled_surface`: every
    zoom, rotation, level and walls mode. On each pan step, two visible
    objects change: one moves a tile, one steps its animation, one moves
    onto the other's tile (stacked), and one moves diagonally. The
    moved object is one the canvas's edge cuts off when the view has
    one, and more than half of the views do. A door moves on one step,
    which changes level 1's openings and must repaint whole. In Cutaway the pointer sweeps, so the mask changes on
    the same frames. The pans are those of the scroll test: every
    direction, both row parities (phase switches) and a jump. Every
    frame is compared bit for bit with an uncached pass (stats, color,
    depth, IDs, pen, drawn rectangles, and the cache's lot depth). Each
    frame is drawn a second time and must hit Tier 2 whole. Steps 0 and
    2 (objects moved, same phase) must patch.
  - `leaving_out_a_moved_objects_old_or_new_rectangle_fails_the_parity_check`:
    an object moved two tiles under a 6-pixel pan, Walls Up and Cutaway.
    The cache's frame patches and matches. The mutant frames, which keep
    the scrolled old pixels in the old rectangle (or the new one) minus
    the other, do not.
  - `doors_moved_under_a_pan_repaint_the_frame_whole`: every level-1
    door and window moved a tile (or removed) under a 6-pixel pan of the
    same phase, every rotation, shadows on and off. The frame must miss
    and match. The door in the first test moves only on a pan that
    changes phase, which misses anyway, so this one is what holds the
    openings check. Doors and windows all move because the parts of a
    wide window open the same walls as their neighbours: moving one part
    can leave the openings, and so the frame, as they were.
- Mutation checks run by hand, not kept: skipping the restage patch,
  dropping the patch's old footprints, or dropping its new footprints
  each fails the first two tests at the first moved frame. Skipping the
  openings check fails the third on parity (the scrolled frame keeps
  the old openings).
- The independent review (GPT-6.2 Sol) found no correctness issue. It
  asked for the third test above, since nothing exercised the openings
  check, and for the doc wording that orders the object patch before
  the scroll.
- The existing live-pan test in `sims-game`
  (`an_unpaused_live_edge_pan_scrolls_frames_and_picks_as_uncached`) now
  keeps 39–40 of every 40 frames, up from 36–39.

## What would reopen this

- A profile where a patch-then-scroll frame's second command generation
  matters. The two could share one generation only by translating
  commands between origins, which this change avoids on purpose.
- Object changes that also change level 1's openings or floor shadows
  turning out common during pans. `Before::All` would cover them, at the
  cost of keeping every command with the surface.
- Scroll-phase misses (an odd row step, or a flat-trim fix-up that
  changes) are now most of the remaining pan misses.
