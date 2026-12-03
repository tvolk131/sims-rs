# Visual Parity Pass 6: Split Floors Only on a Diagonal, and the Last Ratchet Outliers Traced

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-render/src/scene/floors.rs`
  - `crates/sims-render/src/scene/tests/floors.rs`
- **Track:** Visual Parity Pass 6. It fixes the `0x4aff8d` split-floor residual
  from `20261202-ui-and-render-191-parity-residuals.md`, and it diagnoses the
  remaining low ratchet scores against the Complete Collection 1.91 image
  (`sims-image-00400000.bin`, base `0x400000`).

`Saved::FORMAT` (`18`) and `PROTOCOL_VERSION` (`12`) are unchanged. All 28
ratchet scenes keep their hashes and floors (see *Ratchet* below).

## Decision 1: Only a diagonal wall splits a floor tile (`0x4af4a7`, `0x4af4e7`, `0x4afae4`, `0x4aff8d`)

**Native behaviour.** `0x4aee4c` draws a floored tile (`[ebp-0x60]`, guarded
at `0x4af43c..0x4af44d`) as follows:

1. `0x4af485..0x4af4ab` reads byte 0 (the segments) of the tile's 14-byte
   wall cell (`[0x6e552c] → [+0x40 + level*4] → +0xc → [x] → y*0xe`). A zero
   byte jumps straight to the whole-tile path `0x4aff8d`.
2. Otherwise `0x467690` copies the cell. `segments & 0x10` (`0x4af4e7`)
   splits along one diagonal; failing that, `segments & 0x20` (`0x4afae4`)
   splits along the other. Failing both (`0x4afaef`), the tile also goes to
   `0x4aff8d`.
3. Inside a split, the two halves' floors (`+8`, `+0x14`) fall back to the
   tile's floor when both are zero (`0x4af50b..0x4af518`,
   `0x4afb08..0x4afb13`).
4. `0x4aff8d` looks the tile's floor up as it stands through `0x4c6383`, a
   map lookup that returns false for an unknown id (`0x4c63c1`), and draws it
   whole.

So only a diagonal wall splits a tile. A tile whose floor is `255`
(`SPLIT_FLOOR`) without a diagonal finds no sprite for id 255 and draws
nothing, whatever halves its wall cell holds.

**Port.** `Painter::floors` split when `floor == SPLIT_FLOOR` *or* the tile
had a diagonal, so a `255` tile without one drew the two halves kept in its
wall cell. Now:

- `split = wall.segments & (ASCENDING | DESCENDING) != 0`;
- both halves zero gives `[floor, floor]` for any floor, as `0x4af513` does;
- a non-split `255` tile takes the whole-tile path, whose asset lookup finds
  nothing, as `0x4c6383` does.

**Test.**
`only_a_diagonal_wall_splits_a_tile_and_a_whole_split_floor_draws_nothing`
(install-free) checks four cases:

- a `255` tile with a diagonal draws its two halves (top and bottom
  colours);
- a `255` tile with no segments draws neither half;
- the same with a straight west wall;
- the same with west and north walls;
- a plain floor beside a straight wall draws whole.

**Ratchet effect.** None. No scene's frame changes: every hash and every
share is identical before and after, because no tile in the 28 frames holds
`255` without a diagonal.

## Decision 2: The remaining outliers, traced to their causes

Each figure comes from the ratchet's own difference images, decoded in 5-6-5,
and in some cases from temporary probe scenes. The probe scenes were not
kept: `ratchet.txt` is byte-identical to `main`.

### 2a. `pet-dog-near-1` and `pet-dog-near-3` surface (96.88% and 96.85%): redraw-region dither parity

**Pixels.**

| Scene | Diff pixels | First band | Second band | One row up or down explains |
| --- | ---: | ---: | ---: | ---: |
| `pet-dog-near-1` | 10,009 | 7,604 (rows 192–283) | 2,387 (rows 352–383) | 8,983 (89.7%) |
| `pet-dog-near-3` | 10,139 | 7,267 (rows 192–254) | 2,435 (rows 352–382) | 9,070 (89.5%) |

In `pet-dog-near-1` the first run of rows continues to 283 because the dog,
which stands in the band, also differs (its people class).

"Explains" means the original's pixel equals our pixel one row up or one row
down: the grass dither's two rows are swapped. The flipped areas are the
upper parts of grass tiles that straddle rows 255 and 384. They have the
same shape in both shots, although the shots are 271 ticks apart with the
same camera.

**Native mechanism.**

- `0x49da21` seeds its dither parity with `(y + height) & 1` of the
  *clipped* column (`0x49da59`) and toggles it on every drawn row from the
  first (`0x49da9b`). So row `r` takes `(r + clipped_height) & 1`: cutting an
  odd number of rows off *either* end flips the column against an unclipped
  draw. The port has the same rule (`Column::clipped` keeps `y + height`
  and advances the row offset, `grass.rs`).
- In these shots only the upper parts of tiles that straddle rows 255 and
  384 are flipped. That fits a clip that ended there and cut an odd number
  of rows off those columns' bottoms, while the lower parts' clip cut an even
  number off their tops (or they were drawn by another rect).
- The clip comes from `[0x6f0c10]` and `[0x6f0c14]`. When no explicit rect
  is passed, `0x4ad1ab..0x4ad30c` walks the view's rect list `[view+0x88]`
  rect by rect (16 bytes each, `0x4ad374`): it loads each rect into the clip,
  then runs the lot walk `0x4ad4bd`.
- `0x5cdf18` adds a rect (`0x4a8ced`), `0x5ce014` merges lists (`0x4a8f47`,
  `0x4a92f3`), and `0x4a870e` resets the list (`0x4a8f52`). The rects are
  not normalised into disjoint bands: `0x5cdf18` can leave rects that
  partly overlap, so the list's own order decides which clip last painted an
  overlap.
- A boundary at 255 or 384 therefore means that some rect of the redraw
  list ended there on an earlier redraw. Those pixels then survived in the
  persistent back buffer, because later frames redraw only dirty rects.

**Share of the loss.** A temporary probe copy of each scene left out only
rows 192–255 and 349–384:

| Scene | Class | Floor | With the two bands left out |
| --- | --- | ---: | ---: |
| `pet-dog-near-1` | surface | 96.88% | **99.99%** |
| `pet-dog-near-1` | frame | 97.86% | 99.94% |
| `pet-dog-near-3` | surface | 96.85% | **99.99%** |
| `pet-dog-near-3` | frame | 97.83% | 99.88% |

The bands are the whole of the surface loss in both scenes.

**Why it is not fixed here.**

- sims-render already takes parity from the clipped column (`Column::clipped`,
  `for_each_row_packed_in_band`). What it lacks is the original's
  *history*: which redraw region last painted each tile.
- That needs a persistent back buffer and the native region (scroll blits
  and invalidation unions) in sims-game's frame loop, plus each shot's
  region from the capture.
- A fixed strip model was already tried and reverted. Cutting at 128-row
  strips lowered 13 scenes (`20261130-ratchet-scenario3-house69-pet.md`).
  Cutting at 327 lowered all 12 scenes of that time
  (`20261129-ratchet-hover-moving-and-tints.md`).
- The same mechanism explains the smaller grass-row losses in `panel-job`,
  `panel-house`, `far-r0-cut-0816`, `lot96-fair-1016` and
  `home-1002-after-portal` (rows ending at 327, and the stepped band under
  `panel-job`'s porch).

**Handoff (sims-game, harness).**

1. Log the rect list `[view+0x88]` (begin `+0x88`, end `+0x8c`, 16-byte
   rects) at every entry to the walk at `0x4ad1ab`, in the capture's frame
   hook. A single read at the shot is not enough: the list is reset after a
   redraw (`0x4a8f52`), so at the shot it may no longer hold the rects that
   drew the visible pixels.
2. Record that log with each capture.
3. Model the persistent back buffer in the frame loop, and redraw the static
   lot once per logged rect, in the list's order, without merging rects
   into bands.

### 2b. 08:16 cutaway scenes, people class: an unrecorded scene that runs ahead and walks out of phase

**Scenes.** `far-r0-cut-0816` (0.77%), `far-r1-cut-0816` (10.00%) and
`medium-r1-cut-0816` (9.92%) all show one Sim walking left across the front
lawn. These are unrecorded Goth-house scenes: no streams are pinned, and
the frame is the boot replayed to tick 3188 or 3189.

**Pixels.**

- At the pinned tick, our clock reads **8:17** where the original reads
  **8:16**: the clock digits are the panel's only mismatching pixels.
- Our walker is about 65 px further along his path at medium zoom (ours
  centred near x ≈ 75, the original's near x ≈ 135).

**Probe.** Temporary copies of the scene were run at other ticks
(medium-r1 every 6 ticks from 3129 to 3189; far-r0 every 10 from 3128 to
3188):

| Tick | medium-r1 people | far-r0 people | Panel (clock) |
| ---: | ---: | ---: | ---: |
| 3129 | 6.79% | 0.00% (3128) | 99.88% |
| 3147 | 4.82% | 0.00% (3148) | 99.88% |
| 3159 | 12.16% | 0.80% (3158) | 99.99% / 100.00% |
| **3165** | **21.36%** | **11.83% (3168)** | 99.99% / 100.00% |
| 3171 | 17.32% | 1.84% (3178) | 99.99% / 100.00% |
| 3189 | 9.92% | 0.77% (3188) | 99.88% |

**Reading.**

- Near tick 3165 our clock matches (8:16) and the walker stands in about
  the original's place. The best share is still only 21%, because his
  stride is in a different phase.
- So the shot is about 24 ticks behind the scene's pinned tick, and the walk
  cycle is also out of phase. No sampled tick (every 6th at medium, every
  10th at far) reproduces it; a tick between samples was not tried.
- This is replay state: an unrecorded scene has no pinned streams, inputs
  or frame hook. It is not projection, scale, lighting or occlusion.
  `20261121-ratchet-people-parity.md` already measured these at a matched
  pose: 95.57% (medium) and 96.51% (far).

**Handoff.** Replace the three 08:16 scenes with frames from a recorded
capture (streams plus the frame hook), as Scenarios 1–4 did, or re-shoot
them from a recording. Moving the pinned tick to 3165 is *not* proposed:
at best it raises people to 21% at medium, it would re-pin the hashes, and
it would hide a replay gap behind a tuned number.

### 2c. `near-r2-0805` people (83.98%): one standing Sim's animation a tick off

**Pixels.** Every one of the 1,051 diff pixels in the people region lies on
the standing adult behind the stair rail. Bella on the sofa and the child
match.

**Deltas.** The 5-6-5 deltas are ±1 step, balanced in both directions. The
most common are (0, +1, 0) ×90, (−1, −1, −1) ×71, (0, −1, 0) ×65 and
(+1, +1, +1) ×65. No one-pixel shift explains more than 135 of them.

**Reading.** That is texture-sampling drift from a mesh pose one sub-step
apart, not a light, palette or projection error. A light error would be
one-signed; a pose shift would be explained by a neighbour.
`20261121-ratchet-people-parity.md` found this Sim at 99.58% one tick
earlier (2854). That supports an animation-timing difference; which motion
moves (idle breathing or another channel) is not identified.

**Handoff.** As in 2b: the scene is unrecorded, so the animation phase at
the shot is not pinned.

### 2d. `panel-job` and `panel-house` objects (97.63% and 97.61%): the fish tank drawn in the pointer palette

**Pixels.** The fish tank's box (`231..264 × 289..344`) holds **1,427** diff
pixels in each scene, exactly the same number in both. In the original every
tank pixel is about +22 to +24 brighter on each channel. In
`night-interior-1` and `panel-needs-exact`, with the same camera, the tank
matches (median summed delta −1 and −3, against +68 here).

**Native mechanism.**

- This is the pointer palette `+0x620`. `0x4b9299` builds it with
  `0x4b9395(1, 1.0, [0x6f0168] = 0.09)` → `0x49bbfe`, which adds 0.09 to the
  luma and takes no room light.
- The blitter picks it on context `+0x35`, which is `+0x114` bit 0, set
  when the pointer reaches the object (`0x48c8cf` → `0x4320da`). See
  `20261129-ratchet-hover-moving-and-tints.md`.

**Check.**

- Putting our tank pixels through the port's `tint_pointed`
  (`canvas/blend.rs`) reproduces **1,244 / 1,427** (panel-job) and
  **1,245 / 1,427** (panel-house) of them exactly in 5-6-5. All but 39–44
  of the rest are within one step, from re-quantising our already-lit
  pixels.
- So in both shots the tank carried `+0x114` bit 0. *Why* is inferred, not
  shown: the scenes' `pointer` paths (200,290 → 502,548 and 200,290 →
  502,578) run from the lot to the panel button and, as a straight line,
  cross the tank. The recording does not hold the pointer's actual path.
  `0x48c869` clears the previous object's bit when the target changes, and
  `0x48c898..0x48c8b5` sets bit 0 only when the interaction list has
  entries. So a later hover over bare lawn would have cleared it, and
  whether the bit simply stays while the pointer is over the panel is a
  hypothesis to check, not a finding.

**Why it is not fixed here.** sims-render already draws a pointed object
correctly (`Highlights`, `SpriteShading::Pointed`). What is missing is
upstream:

- knowing which object the original had pointed at the shot;
- a scene pointer allowed to cross or rest on an object. The harness
  forbids that (it moves straight to each listed point,
  `tests/ratchet/runner.rs`), because hovering an object lists its
  interactions, which changes the lot.

Both live in `crates/sims-game/src/` and `crates/sims-game/tests/ratchet/`.

**Share of the loss.** Temporary probe copies left out only the tank's box,
then the tank and the bob:

| Scene | Objects floor | Tank left out | Tank and bob left out |
| --- | ---: | ---: | ---: |
| `panel-job` | 97.63% | **99.79%** | **99.96%** |
| `panel-house` | 97.61% | **99.75%** | — (no bob) |

**Other objects losses.** The plumb bob over the selected Sim (114 px in
`panel-job`, at x 55..90, y 100..145) spins, as other scenes' `leave_out`s
already say.

**Handoff (sims-game).**

1. Record the original's pointed object (`+0x114` bit 0) with each capture,
   and let a scene name it.
2. Then check whether the bit really persists over the interface
   (`0x48c869`, `0x48c8cf`), and port that to the game's hover state if
   so.

Either would lift objects to about 99.8%, or 99.96% in `panel-job` with
the bob left out as elsewhere.

## Residual found in review: a diagonal cell with a cardinal wall after a turn

A review pointed at the wall-cell rotation `0x467690` → `0x53bc7d..0x53be52`.
Its loop walks the segment bits below `0x20` (`0x53be39..0x53be46`) and never
handles bit `0x20` itself, so a cell holding `ASCENDING` together with a
straight segment (for example `EAST`, mirrored from a neighbour's west
wall, `sims-sim/src/load.rs`) may reach the floor pass without its diagonal
at some rotations. The floor pass would then draw the tile whole (nothing,
for floor 255), where the port tests the unrotated bits and splits. This
predates this change and is not yet traced: the next floor/wall pass should
trace `0x53bc7d..0x53be52` from its start and compare the rotated segments
the floor pass sees with `WallCell::segments` at each rotation.

## Ratchet

28 / 28 `ratchet: ok`. Every scene keeps its pinned hash and floors. The
before and after shares are identical, so `ratchet.txt` is not re-pinned:

| Scene | frame | surface | objects | people | panel |
| --- | ---: | ---: | ---: | ---: | ---: |
| `near-r2-0712-bench` | 99.99% | 100.00% | 100.00% | 99.67% | 99.99% |
| `near-r2-0805` | 99.75% | 99.99% | 99.99% | 83.98% | 99.99% |
| `far-r0-cut-0816` | 99.81% | 99.86% | 99.91% | 0.77% | 99.88% |
| `far-r1-cut-0816` | 99.87% | 99.93% | 99.91% | 10.00% | 99.88% |
| `medium-r1-cut-0816` | 99.57% | 99.72% | 99.99% | 9.92% | 99.88% |
| `near-r3-down-0816` | 99.78% | 99.72% | 99.93% | - | 99.88% |
| `near-r0-up-0816` | 99.98% | 100.00% | 100.00% | - | 99.88% |
| `night-far-r0-cut-2153` | 99.90% | 99.98% | 100.00% | - | 99.19% |
| `lot96-fair-1016` | 99.89% | 99.89% | 99.89% | 94.22% | 99.93% |
| `lot96-vendor-1031` | 99.92% | 99.93% | 99.96% | 93.81% | 99.97% |
| `lot96-vendor-1046` | 99.87% | 99.99% | 99.96% | 94.51% | 99.59% |
| `home-1002-after-portal` | 99.57% | 99.48% | 99.79% | 96.23% | 99.82% |
| `downtown-bella-mortimer-near` | 99.88% | 99.96% | 99.78% | 99.65% | 99.97% |
| `downtown-bella-mortimer-near-2` | 99.88% | 99.93% | 99.81% | 99.61% | 99.97% |
| `downtown-post-outfit-sim` | 99.97% | 100.00% | 99.90% | 99.81% | 100.00% |
| `downtown-home-after-return` | 99.86% | 99.91% | 99.98% | - | 99.68% |
| `night-interior-1` | 99.93% | 99.90% | 99.98% | 100.00% | 99.99% |
| `pie-open-a` | 99.71% | 99.63% | 99.71% | 100.00% | 99.97% |
| `panel-job` | 99.34% | 99.50% | 97.63% | 98.57% | 99.99% |
| `panel-house` | 99.07% | 99.09% | 97.61% | 99.79% | 99.99% |
| `panel-needs-exact` | 99.36% | 99.07% | 99.76% | 100.00% | 99.99% |
| `pet-overview` | 99.92% | 99.92% | 99.88% | 99.61% | 99.99% |
| `pet-dog-near-1` | 97.86% | 96.88% | 99.36% | 90.52% | 100.00% |
| `pet-dog-near-3` | 97.83% | 96.85% | 99.24% | 99.57% | 100.00% |
| `pet-kneel` | 99.88% | 100.00% | 99.01% | 99.54% | 99.97% |
| `pet-kitchen` | 99.88% | 99.95% | 99.59% | 99.68% | 100.00% |
| `pet-groceries` | 99.85% | 99.95% | 99.82% | 97.46% | 99.70% |
| `pet-plate` | 99.86% | 99.94% | 99.52% | 99.67% | 100.00% |

A `-` is a class with no pixels in the frame. With `SIMS_RATCHET` unset the
test prints `ratchet: skipped: no assets`.
