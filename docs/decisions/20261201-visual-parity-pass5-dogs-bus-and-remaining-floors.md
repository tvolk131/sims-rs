# Visual Parity Pass 5: Back-to-Front Terrain/Floor Interleaving, Diagonal-Wall Room Lighting, and Unified Moving-Object Deferral

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-render/src/canvas.rs`
  - `crates/sims-render/src/scene.rs`
  - `crates/sims-render/src/cache.rs`
  - `crates/sims-render/src/lib.rs`
  - `crates/sims-render/src/assets.rs`
  - `crates/sims-render/src/pools.rs`
  - `crates/sims-game/src/game/drawing.rs`
  - `crates/sims-game/src/game/tests.rs`
  - `crates/sims-game/tests/ratchet.txt`
- **Track:** Visual Parity Pass 5 (grass/floor seams, diagonal-wall split lighting and lamp filtering, unified moving-object deferral after 3D people, full-view censor shadow depth, and audit of remaining low-floor ratchet scenes).

All changes are pure rendering parity fixes. `Saved::FORMAT` (`18`), `PROTOCOL_VERSION` (`12`), `sims-vm` simulation hashes, and all existing ratchet floors are preserved with **0 lowered floors** and strictly raised floors across **12 of 28** baseline scenes.

## Decision 1: Per-Tile Back-to-Front Terrain + Floor Interleaving and Unconditional Grass Writes (`0x4ad4bd`, `0x4aee4c`, `0x49da21`, `0x49d902`)

**Native behavior.**

- `0x4ad4bd` walks level-1 tiles in strict view back-to-front diagonal strip order (`vx + vy` ascending, `vx` ascending across rotated lot bounds) and calls `0x4aee4c` per tile.
- Inside `0x4aee4c`, each tile draws its terrain grass (`0x4af029..0x4af1c0` -> `0x4c42f0` -> `0x49cecc`), then its floor tile (`0x4af43c..0x4b0000`), then pond/water (`0x4b0005..0x4b010c`).
- Both grass rasterizers — the 4-pixel column fill (`0x49da21`: `0x49daa4..0x49dabe`) and the vertical grass-blade stroke (`0x49d902`: `0x49d99b..0x49d9b3`, `0x49da00..0x49da13`) — write color and depth **unconditionally with no Z-test**. Because tiles are visited back-to-front, grass blades on a nearer unfloored tile naturally protrude upward over the front edge of a floor tile behind them, while a floor tile on a nearer tile overwrites any grass drawn on tiles behind it.
- In native 1.91, base pool coping (`0x4ae63b..0x4ae839`) draws before each tile's floor shadow (`0x4ae9d3` -> `0x4b10c4`), and the full-view path can also run a separate pool-surface pass (`0x4b0c80` at `0x4a93c9`) after the lot traversal returns. In the port, `pool` and `shadow` run together in a second pass after the ground+floor walk so nearer unconditional grass tiles never overwrite earlier floor shadows or pool coping (the separate full-view `0x4b0c80` surface pass is not modeled independently).

**Port.**

- `Canvas::plot_grass_span`, `Canvas::plot_grass_blade`, `CanvasBand::plot_grass_span`, and `CanvasBand::plot_grass_blade` (`crates/sims-render/src/canvas.rs`) now write color, clamped depth, and ID unconditionally (still skipping `depth > u16::MAX`).
- `Painter::floors` (`crates/sims-render/src/scene.rs`) now walks tiles in view back-to-front `(vx + vy, vx)` diagonal order, interleaving each level-1 tile's `terrain`, optional `terrain_grid`, `floor`, and `water` before running `pool` and `shadow` in a second pass.
- **Impact:** Eliminates the sidewalk/yard grass-blade seam across `pet-dog-near-1`, `pet-dog-near-3`, `pet-kneel` (`surface` reaches `100.00%`), `near-r3-down-0816`, and the interior/yard diagonal floor edges.

## Decision 2: Diagonal-Wall Dual-Half Split Floors and Per-Half Room Lamp Filtering (`0x4af4e7`–`0x4aff8d`, `0x467297`–`0x4672cb`, `0x4aec34`, `0x4899d5`, `0x4aeca9`)

**Native behavior.**

- In `0x4aee4c`, `0x4af4e7` (`segments & 0x10`, ascending diagonal) and `0x4afae4` (`segments & 0x20`, descending diagonal) split **any** floored tile carrying a diagonal wall into two triangular halves — not only tiles whose floor ID equals `SPLIT_FLOOR`. When both `split_floors` entries are zero (`0x4af50b..0x4af518`, `0x4afb08..0x4afb13`), both halves fall back to the tile's uniform floor ID (`[floor, floor]`).
- When one half of a split tile has a missing/invalid room ID (`>= 0xfffb`, `0x467297..0x4672cb`), native aliases the missing half to the valid room's light and clears split lamp filtering so neither half falls back to full light (`255`) or gets spuriously filtered.
- When both halves have distinct valid rooms (`0x4af5bc..0x4af6b8`, `0x4af7c7..0x4af8d0`, `0x4afbbe..0x4afcc4`), each half samples its own room's light level and filters the tile's 2-slot lamp record: `0x4aec34` recovers each lamp's source tile (`tile - offset`), `0x4899d5` reads that source tile's room ID, and `0x4aeca9` removes any lamp whose room ID differs from the half's room. Previously the port only split `SPLIT_FLOOR` tiles and never filtered tile lamps by room, causing indoor lamp light to bleed across diagonal walls into adjacent darker/outdoor rooms (e.g. `night-interior-1`, `pie-open-a`, `panel-job`, `panel-house`, `panel-needs-exact`).

**Port.**

- Added `Painter::lamps_at_filtered` (`crates/sims-render/src/scene.rs`) implementing `0x4aec34` -> `0x4899d5` -> `0x4aeca9`.
- Updated `Painter::floors` to split whenever `floor == lot::SPLIT_FLOOR || wall.segments & (lot::ASCENDING | lot::DESCENDING) != 0`, fall back to `[floor, floor]` when both `split_floors` are zero, alias a missing secondary room to the valid half (`0x467297..0x4672cb`), sample each half's room light, and filter tile lamps by that half's room whenever both halves belong to distinct valid rooms.

## Decision 3: Deferring Animated and Transient Moving Objects to the Unified Moving Pass (`0x4aacb9`, `0x457588`, `0x4aa1d7`) and Full-View Censor Shadow Depth

**Native behavior.**

- `0x4aacb9` populates the moving 2D sprite list (`[esi + 0x1c8]`, drawn by `0x4aa1d7` after 3D people `0x4a9458`) with:
  1. every non-person holder tree containing a person,
  2. every unheld non-person root whose definition is animated and has graphics (`[def + 0xca] & 1` at `0x4aae0b` and `0x457588` at `0x4aae25`: `OBJD` word 10 `graphics != 0` or word 4 `dynamic_base != 0`), plus every unheld non-person holder whose direct slots hold an animated object (`0x4aad90..0x4aae57`, no graphics check on the holder), and
  3. every unheld transiently moving non-person root with graphics (`0x4aae79..0x4aaea7`, `0x4aaedd`).
- Previously, the port only deferred `holds_person(world)` out of `Pass::Lot`; animated objects (such as translucent glass/ride fixtures and active booths) drew in `Pass::Lot` *before* 3D people, causing 3D people standing behind a translucent animated sprite to overwrite it instead of blending through it (`lot96-vendor-1046` translucent shaft triangle, +116 px / +0.09% on `objects`).
- Native `0x44054c` sorts `[esi + 0x1c8]` by rotated view tile `(vx + vy, vx - vy)` without comparing floor level or equal-tile order. For deterministic equal-tile ordering matching `Painter::objects`'s `draw_key`, the port breaks equal `(vx + vy, vx - vy)` ties by `TilePlaces` (`LINKED_AFTER`, word 26) and then ascending `root_id`.
- On full-view redraws (`0x4a8de6`), 3D people do not write `[0x6f0c20]` while moving 2D sprites (`0x4a94ab` -> `0x4aa1d7`) write both color and depth after passing the software Z-test (`0x4bbbd9`, `0x4bbc8b..0x4bbc96`) before `0x4a8e6c` -> `0x4ac301` reads `[0x6f0c20]`. Because our port writes 3D mesh depth into `Canvas::depth` so Sims stay cleanly in front of background sprites, updating the censor shadow depth only when a moving sprite **wins** the main depth test (`d <= canvas.depth[i] + slack`) guarantees that any visible 3D Sim pixel (`mesh < sprite <= censor_plane < static_lot`) stays at `lot_depth` and is always mosaicked, while winning foreground moving sprites remain unmosaicked and color-only draws leave censor depth untouched.

**Port.**

- Added `Definition::has_graphics` (`crates/sims-render/src/assets.rs`, matching `0x457588`) and `moving_roots_classified` (`crates/sims-render/src/scene.rs`, shared by `moving_pass_objects`, `Painter::objects`, and `cache::Order`), and applied the same `0x4aae7f..0x4aaea7` (`!in_slot` + `has_graphics()`) gate to `highlights.moving` in both `moving_pass_objects` and `Painter::objects`.
- Added `sims_render::moving_pass_objects` returning `holds_person`, `moving_roots_classified` subtrees, and unheld `highlights.moving` roots with `has_graphics()`, while excluding the full Buy Mode `preview` `(cursor, held)` multipart groups (`multi_tile_group_in`) and their slot subtrees so `Pass::Lot` keeps rendering every blocked-preview part with `buy_preview_overrides` and `SpriteShading::Blocked` (`0x42242f`).
- Added `sims_render::draw_moving_pass_for_objects` and `LotCache::draw_static_lot_with_preview_options_highlights_and_dirty` (`crates/sims-render/src/cache.rs`), wired in `Game::draw` (`crates/sims-game/src/game/drawing.rs`), and added all drawn `deferred_moving` rects to `cur_dynamic_rects` (and `cur_restore_full_rects`) for Tier-2 partial dirty restores and present damage.
- Refactored `draw_moving_pass_for_objects` to reuse a single `Painter`, a single `Cut` mask, and a single `listed_in` table (`O(M)` direct object lookup via `Painter::draw_single_moving_object`), flushing commands before each person's headline to preserve strict `0x459da3` slot-before-headline ordering.
- Replaced the boolean `depth_write_mask` + post-hoc merge with `Canvas::begin_censor_depth_tracking(lot_depth)` / `Canvas::take_censor_depth()` (`crates/sims-render/src/canvas.rs`): only when a Sim is censored on a full-view redraw, depth-writing moving 2D sprites and SPR2 headlines update a shadow depth buffer seeded from `lot_depth` whenever they win the main depth test (keeping visible 3D Sim pixels mosaicked, excluding winning foreground sprites from the mosaic, leaving color-only kind-7 pictures and legacy color-only sprites untouched, and incurring zero cost when no Sim is censored).

## Ratchet Verification (Before / After)

All 28 baseline scenes pass with **0 lowered floors** and strictly raised floors across **12 scenes**:

| Scene | Metric | Before | After | Delta |
| --- | --- | ---: | ---: | ---: |
| `near-r3-down-0816` | `surface` | 99.70% | 99.72% | +0.02% |
| `lot96-fair-1016` | `objects` | 99.88% | 99.89% | +0.01% |
| `lot96-vendor-1031` | `objects` | 99.95% | 99.96% | +0.01% |
| `lot96-vendor-1046` | `frame` | 99.85% | 99.87% | +0.02% |
| `lot96-vendor-1046` | `objects` | 99.87% | 99.96% | +0.09% |
| `night-interior-1` | `frame` | 99.91% | 99.93% | +0.02% |
| `night-interior-1` | `surface` | 99.88% | 99.90% | +0.02% |
| `night-interior-1` | `objects` | 99.90% | 99.98% | +0.08% |
| `pie-open-a` | `frame` | 99.69% | 99.71% | +0.02% |
| `pie-open-a` | `surface` | 99.62% | 99.63% | +0.01% |
| `pie-open-a` | `objects` | 99.64% | 99.71% | +0.07% |
| `panel-job` | `frame` | 99.32% | 99.34% | +0.02% |
| `panel-job` | `surface` | 99.48% | 99.50% | +0.02% |
| `panel-job` | `objects` | 97.56% | 97.63% | +0.07% |
| `panel-house` | `frame` | 99.05% | 99.07% | +0.02% |
| `panel-house` | `surface` | 99.07% | 99.09% | +0.02% |
| `panel-house` | `objects` | 97.53% | 97.61% | +0.08% |
| `panel-needs-exact` | `frame` | 99.34% | 99.36% | +0.02% |
| `panel-needs-exact` | `surface` | 99.05% | 99.07% | +0.02% |
| `panel-needs-exact` | `objects` | 99.69% | 99.76% | +0.07% |
| `pet-dog-near-1` | `frame` | 97.81% | 97.86% | +0.05% |
| `pet-dog-near-1` | `surface` | 96.81% | 96.88% | +0.07% |
| `pet-dog-near-3` | `frame` | 97.78% | 97.83% | +0.05% |
| `pet-dog-near-3` | `surface` | 96.77% | 96.85% | +0.08% |
| `pet-dog-near-3` | `objects` | 99.23% | 99.24% | +0.01% |
| `pet-kneel` | `frame` | 99.82% | 99.88% | +0.06% |
| `pet-kneel` | `surface` | 99.90% | 100.00% | +0.10% |

All other 16 baseline scenes retain their floors with **0 regressions**.

## Remaining Lowest Floors Audited (Proven Non-Render Residuals)

1. **Historical dirty-rect grass dither parity bands (`pet-dog-near-1` `surface 96.88%`, `pet-dog-near-3` `surface 96.85%`, `panel-house` `surface 99.09%`):** Pixel-level RGB565 inspection confirms every differing grass pixel in the horizontal/stepped bands (`y=192..254`, `7,267 px`; `y=349..387`, `2,421–2,477 px`) is a 1-bit dither parity flip (`(clipped_y + clipped_height) & 1` at `0x49da59`) bounded by historical rectangular dirty-rect redraws in 1.91's backbuffer. Full-frame renders intentionally draw uniform parity.
2. **Unrecorded boot-scene 1-minute live drift (`far-r0-cut-0816` `people 0.77%`, `far-r1-cut-0816` `people 10.00%`, `medium-r1-cut-0816` `people 9.92%`):** Clock digits confirm the port's unrecorded boot replay sits ~1 game-minute (~22 ticks, ~62 px walker displacement) ahead of the frozen reference capture; projection, scale, and shading at matched pose were already proven `95.6%–96.5%` in `docs/decisions/20261121-ratchet-people-parity.md`.
3. **1-tick idle breathing animation phase (`near-r2-0805` `people 83.98%`):** The seated adult and walking child match at ~99%; the standing adult differs by 1 breathing-animation tick (`1,051` px) past tick `2854`'s `99.58%` match (`20261121-ratchet-people-parity.md`).
4. **Sub-frame walk-cycle animation phase (`pet-dog-near-1` `people 90.52%`, `lot96-vendor-1031` `people 93.81%`, `lot96-vendor-1046` `people 94.51%`, `pet-groceries` `people 97.46%`):** Remaining diffs are narrow leg/limb silhouette fringes (~15–30 px) from sub-frame animation clock phase on walking characters and pets, plus unmasked spinning selection indicators.
5. **Equal-tile equal-depth native sort non-determinism (`pet-kneel` `objects 99.01%`):** On the front window tile shared by an animated window and animated curtain at identical `(vx + vy, vx - vy)` and depth, 1.91's tie-free `0x44054c` sort drew the window over the curtain in `pet-overview`, `pet-dog-near-1`, and `pet-dog-near-3`, then swapped them in `pet-kneel` after registry churn. Using `TilePlaces` as the deterministic tiebreaker matches `draw_key` and 3 of the 4 scenes.
