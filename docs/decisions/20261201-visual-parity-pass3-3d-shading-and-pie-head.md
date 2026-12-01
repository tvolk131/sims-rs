# Visual Parity Pass 3: 3D People Draw Order, Animation Rotation Thresholds, and Pie-Head Audit

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-game/src/game/drawing.rs`
  - `crates/sims-game/src/game/tests.rs`
  - `crates/sims-people/src/animation.rs`
  - `crates/sims-people/src/skin.rs`
  - `crates/sims-game/tests/ratchet.txt`
- **Track:** Visual Parity Pass 3 (3D people RGB565 shading / rasterizer / placement / draw-order parity and pie-menu 3D floating head audit).

All changes are pure rendering / posing parity fixes. `Saved::FORMAT` (`18`), `PROTOCOL_VERSION` (`11`), `sims-vm` simulation hashes, `Character Detail` Low/Medium/High tinting, and rasterizer performance are unchanged.

## Decision 1: Draw 3D People and Censor Mosaic Before Moving 2D Sprites

**Native behavior (`0x4a9449`–`0x4a94ab` and `0x4b34fd`–`0x4b3532`).** Both the full house-view draw (`cIsoView::Draw`, `0x4a93e9`) and the dirty-rect redraw (`0x4b3489`) execute in three distinct passes:

1. **3D people and overhead indicators** (`0x4a9458` → `0x4ab56d`, composited at `0x4a9489` / `0x4b34fd` → `0x4b017b`).
2. **Censor mosaic** (`0x4b3510` → `0x4ac707`), depth-tested against the static lot depth buffer captured before 3D people and moving 2D sprites.
3. **Moving 2D sprites** (`0x4a94ab` / `0x4b3532` → `0x4aa1d7`), which invokes `cXPerson::Draw2D` (`0x459da3`) for held slot objects (`0x459e45`–`0x45a027`) and active person headlines (`0x45a07b`–`0x45a100`), together with objects holding people (benches, chairs).

**Root cause.** `Game::draw` previously drew each person's held sprites and headline inside the per-person callback *before* the 3D mesh was rasterized. When a carried sprite had semi-transparent alpha edges in front of the person's body, those fringe pixels alpha-blended against the background behind the person and wrote Z-depth that subsequently occluded the 3D mesh (producing an 85+ pixel border artifact around carried sprites in `pet-groceries`). That inverted order also forced `Game::draw` to maintain a scratch `censor_canvas` whenever any person was censored.

**Port.** `crates/sims-game/src/game/drawing.rs` now records each visible person's attach points during `draw_in_viewport_tracked_holding`, captures `people_ids` and renders `draw_censor` directly against `lot_depth`, and then runs the moving 2D sprite pass (`draw_held_by_highlighted`, `draw_person_headline`, and `draw_held_except_highlighted`). The obsolete `any_censored_person` / `censor_canvas` workaround is removed.

## Decision 2: Match Native `cAnimLayer::Update` Rotation Blend Thresholds and Layer-Wide Frame Timing

**Native behavior (`0x597ebb`–`0x597fa6`, `0x598370`–`0x598445`, `0x593989`–`0x593aef`).**

1. **Layer-wide frame timing (`0x597ebb`–`0x597fa6`).** `cAnimLayer::Update` computes `position = phase * layer.frames`, `first = floor(position)`, `second`, `blend = position - first`, and `inv_blend = 1.0 - blend` once per layer from `layer.frames` (`[esi + 0x38]`) before iterating over motions, for both interpolated and snapped updates.
2. **Rotation interpolation thresholds (`0x598370`–`0x5983a8`, `0x593989`–`0x593aef`).** Before checking `inv_blend`, `0x598377` initializes the bone's sampled rotation to `rot[first]`. It then compares `inv_blend` against `[0x666a4c]` (`0.01f`) at `0x59837c` and skips the quaternion interpolation call `0x593989` whenever `inv_blend <= 0.01f` (`blend >= 0.99f`), leaving `rot[first]` intact even though translation (`0x598226`–`0x598331`) still interpolates linearly by `blend`. Inside `0x593989`, `inv_blend >= 0.99f` (`[0x6720e0]`, `blend <= 0.01f`) also snaps to `rot[first]` (`0x593aa5`). Thus both ends of the interval (`blend <= 0.01` and `blend >= 0.99`) resolve to `rot[first]`.
3. **Layer weight thresholds (`0x5983cf`–`0x59840a`, `0x59856f`–`0x5985b0`).** When `weight < 1.0`, `weight <= 0.01f` keeps the pose below and `weight >= 0.99f` replaces it directly with the sampled rotation.

**Root cause.** `Clip::apply_with_interpolation` previously ran `nlerp` across the entire `0.0..=1.0` blend range and only applied `layer_frames` when `interpolate == false`. On frames where `blend >= 0.99` (notably `blend = 0.99923` on the moving ride-cart person in `lot96-vendor-1031`), our renderer rotated the skeleton one keyframe ahead of 1.91 while keeping the same interpolated translation, causing 332 differing pixels on that single character.

**Port.** `crates/sims-people/src/animation.rs` now derives `(first, second, blend)` once from `layer_frames` when provided (clamping indices to `motion.frames - 1` per motion) and applies the exact `0.01f` / `0.99f` rotation thresholds for both inter-frame interpolation and layer-weight blending.

## Decision 3: Skinning, RGB565 Shading, and Pie-Head Parity Audit

1. **Vertex skinning (`crates/sims-people/src/skin.rs`).** Disassembly of `0x59a020`–`0x59a170`, `0x59a4e9`, `0x59a55a`–`0x59a626`, and `0x49b698` confirms that 1.91 transforms primary vertices per bone binding, blends secondary vertices with `((32768 - w) * base + w * blend) / 32768` on both position and normal, and re-normalizes blended normals. `skin.rs` already matches this formula; its module documentation is updated from unverified to verified.
2. **RGB565 texture expansion and Gouraud shading (`crates/sims-people/src/lot.rs`).** Across all 28 golden scenes, lit night-time interiors (`night-interior-1` and `panel-needs-exact`) already score `100.00%` on `people`, confirming that directional light + `D3DLIGHT_PARALLELPOINT` room lamps + MSB bit-replicated 5-6-5 texel expansion + half-up 8-bit modulation match Direct3D 6 interior pixels.
3. **Pie-menu 3D floating head (`crates/sims-people/src/pie_head.rs`).** Disassembly of `0x462576`–`0x462778` and inspection of reference pie captures confirm that idle/highlighted ambient (`0.8` / `1.0`), `Y_OFFSET = 14`, `SCALE_PIXELS = 56√2`, the 400 ms pop-in ramp, and 8-way compass easing match native code. On `pie-open-a`, every interior pixel of the 3D head matches 1.91 bit-for-bit in RGB565, with only 4 single-pixel triangle-edge ties (the remaining diffs in the `people` class come from the spinning overhead indicator and the animated background object visible behind the radial backdrop).

## Ratchet Verification (Before / After)

All 28 baseline scenes pass with **0 lowered floors** and strictly raised floors on all improved scenes:

| Scene | Metric | Before | After | Delta |
| --- | --- | ---: | ---: | ---: |
| `lot96-vendor-1031` | `frame` | 99.85% | 99.92% | +0.07% |
| `lot96-vendor-1031` | `surface` | 99.92% | 99.93% | +0.01% |
| `lot96-vendor-1031` | `people` | 76.59% | 93.81% | +17.22% |
| `lot96-vendor-1046` | `people` | 94.06% | 94.51% | +0.45% |
| `pet-groceries` | `frame` | 99.83% | 99.85% | +0.02% |
| `pet-groceries` | `objects` | 99.74% | 99.82% | +0.08% |

(`night-far-r0-cut-2153` and `pet-overview` also re-pinned their frame hashes under the rotation-threshold fix with unchanged rounded percentages and 0 regressions.)

## Remaining Diffs Documented for Pass 4

- **Sub-pixel UV / triangle-edge ties:** At near zoom (e.g., `pet-groceries`, `pet-kitchen`, `pie-open-a`), a small set of isolated pixels differ by one texel or one RGB565 quantization step along triangle or texel boundaries between our software rasterizer and Direct3D 6's fixed-point interpolators.
- **2D moving-sprite vs. 2D translucent-object layering:** In `lot96-vendor-1046`, the largest remaining cluster (~110 pixels) is a translucent 2D booth sprite overlapping an adjacent 2D ride track sprite (outside 3D character rendering).
- **Unrecorded-scene and animated-indicator phase drift:** `near-r2-0805` (unrecorded scene without `paused_ticks`), `pie-open-a`, and `pet-dog-near-1` have expected phase diffs on spinning overhead indicators or unpaused characters.
