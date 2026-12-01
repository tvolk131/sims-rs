# Visual Parity Pass 4: Unified Moving-Sprite Pass, Full-View Censor Order, and HUD Parity

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-render/src/canvas.rs`
  - `crates/sims-render/src/scene.rs`
  - `crates/sims-render/src/lib.rs`
  - `crates/sims-game/src/people.rs`
  - `crates/sims-game/src/game/drawing.rs`
  - `crates/sims-game/src/game/commands.rs`
  - `crates/sims-game/src/game/tests.rs`
  - `crates/sims-ui/src/pie.rs`
  - `crates/sims-ui/src/hud.rs`
  - `crates/sims-vm/src/boot.rs`
  - `crates/sims-game/tests/ratchet.txt`
- **Track:** Visual Parity Pass 4 (Pass 3 draw-order residuals, HUD and camera parity audits, and remaining 28-scene visual ratchet diffs).

All changes are pure rendering, HUD layout, and camera-view parity fixes. `Saved::FORMAT` (`18`), `PROTOCOL_VERSION` (`12`), `sims-vm` simulation hashes, and all existing ratchet floors are preserved with **0 lowered floors**.

## Decision 1: Unified View-Tile-Sorted Moving-Sprite Pass (`0x4aa1d7`) and Full-View vs. Dirty-Rect Censor Order (`0x4a8de6` / `0x4b3489`)

**Native behavior (`0x4a8de6`, `0x4a9262`, `0x4a94ab`, `0x4a8e42`, `0x4a8e6c`, `0x4b3489`, `0x4b34fd`, `0x4b3510`, `0x4b3532`, `0x440397`, `0x440489`, `0x44054c`, `0x4aacb9`, `0x4aa1d7`, `0x437c56`, `0x459da3`, `0x4ac301`, `0x4ac707`).**

1. **Unified tile-sorted moving-sprite list (`0x4aa1d7`).** The presenter's list builder (`0x4aacb9`) collects root moving objects (objects with no holder, climbing via `0x4325b5`) and sorts them in one list (`0x440397` -> `0x440489` -> `0x44054c`) by view-rotated tile `(vx + vy, vx - vy)` ascending with no floor-level comparison. Native `0x44054c` treats equal `(vx + vy, vx - vy)` keys as ties, leaving same-tile order to the native registry walk and sort; the port breaks equal-tile ties deterministically by ascending `root_id` (matching `scene.rs`'s existing `object_order` convention). Walking each root draws non-person containers before their slot children (`0x437c56`) and invokes `cXPerson::Draw2D` (`0x459da3`) at each person's root or slot position: hidden people return immediately (`0x459dbb`), slots `0, 2, 3, 4` draw in native order (`0x459e25`–`0x45a047`, recursing into nested people and objects), and active headlines draw last (`0x45a07b`–`0x45a100`).
2. **Full-view vs. dirty-rect censor ordering (`0x4a8de6` vs. `0x4b3489`).**
   - Dirty-rect redraws (`0x4b3489`) lock the buffers (`0x4b34fd` -> `0x4b017b`), run the censor mosaic (`0x4b3510` -> `0x4ac707`) against static lot depth, and then run the moving 2D sprite pass (`0x4b3532` -> `0x4aa1d7`).
   - Full-view redraws (`0x4a8de6`) call `0x4a9262` (static lot -> 3D people -> `0x4a94ab` moving 2D sprites `0x4aa1d7`), and only after `0x4a9262` returns do they lock the buffers (`0x4a8e42` -> `0x4b017b`) and run the censor mosaic (`0x4a8e6c` -> `0x4ac707`). Inside `0x4ac301`, the mosaic reads both the live backbuffer color (`[0x6f0c1c]`) and live backbuffer Z-buffer (`[0x6f0c20]`), skipping any pixel whose depth is at or closer than the censor plane (`depth <= censor_depth` at `0x4ac506` and `0x4ac67c`). Because 3D people in 1.91 do not write `[0x6f0c20]` while moving 2D sprites do (accepting `<=` ties), a moving 2D sprite at or closer than the censor plane remains unmosaicked while moving-sprite pixels strictly farther than the censor plane (`depth > censor_depth`) participate in the mosaic block average.

**Port.**

- `sims_render::draw_moving_pass_highlighted` (`crates/sims-render/src/scene.rs`) unifies visible people (`person_moving`) and non-person holders (`holds_person`) into a single root list sorted by `(vx + vy, vx - vy, root_id)` ascending (`moving_root_key`), guards every slot traversal and skip walk by immediate holder (`moving_direct_holder`) so stale slot entries never steal or suppress a person held elsewhere (even under the same root), walks non-person containers in `0x437c56` order, and walks each person in native `0x459da3` order (early exit if hidden, slots `0, 2, 3, 4` before headline).
- `Game::draw` (`crates/sims-game/src/game/drawing.rs`) dispatches on `self.lot_cache.last_restore_was_partial()`:
  - When partial (dirty-rect redraw, `0x4b3489`): runs `draw_censor` against static `lot_depth` first, then `draw_moving_pass_highlighted`.
  - When full-view (`0x4a8de6`): enables exact per-pixel depth-write tracking (`Canvas::begin_depth_write_tracking` / `take_depth_write_mask`) only when `!self.open_pack_mode && self.people.has_censored()`, runs `draw_moving_pass_highlighted` (recording depth writes on depth-writing sprite and headline blits while leaving color-only kind-7 headline pictures and legacy color-only sprites unmarked), and then merges `full_view_censor_depth` from `lot_depth` updated wherever `depth_writes[i] != 0` before calling `draw_censor`. When no person is censored, `depth_write_mask` stays `None` with zero extra allocation or SIMD fast-path overhead.

## Decision 2: Pie-Menu Label Drop Shadow (`0x60b215`–`0x60b28b`) and Report Card Grade Centering (`0x532c08`–`0x532c4a`, `0x5e3f3c`–`0x5e4017`)

1. **Pie-menu drop shadow (`crates/sims-ui/src/pie.rs`).** Disassembly of `cTSFont` flag `0x10` (`0x60b215`–`0x60b28b`) shows the shadow pass pushes solid black (`push 0` at `0x60b22b`) at offset `(+2, +2)` (`0x60b240`–`0x60b24d`) before drawing the foreground text. The port previously used an unverified `[0, 0, 82]` shadow at `(+1, +1)`, accounting for ~885 differing pixels in `pie-open-a`. Switching `SHADOW` to `[0, 0, 0]` and the draw offset to `(+2, +2)` resolves those pixels directly.
2. **Child Report Card grade alignment (`crates/sims-ui/src/hud.rs`).** Disassembly of `0x532c08`–`0x532c4a` and `cTSWinButton::Draw` (`0x5e3f3c`–`0x5e4017`) shows the Report Card grade button spans `panel.width` by `font.line_height` at `y = (panel.height - font.line_height) / 2`, and `cTSWinButton::Draw` centers its text horizontally by `font.box_width` and vertically by the `'A'` glyph bounding box (`text_box_y`). `draw_report_card` previously centered by `font.width` and raw `font.line_height`, shifting the grade down by 2 px on `panel-job` (239 differing panel pixels).

## Decision 3: HUD & Camera Parity Audits (Need-Bar Trends, Post-Return Funds Flash, Camera Rotation)

1. **Need-bar trend arrows (`cWinDeltaMeter`, `0x4ce390`, `0x4cee89`, `0x51ce79`, `0x50c2fa`).**
   - In 1.91, `0x4ce390` advances the live-panel `Pacer` (`+0x200`) unconditionally outside `DoModal` using `needs_period_ms(speed)` (`0x4cee89`): `1000 ms` at Normal speed, `333 ms` at Fast, `48 ms` at Ultra, and `4095 ms` when paused (`period_ms(0) == 172`).
   - Thus active arrows remain visible right after pausing (explaining the red falling arrows in paused 1.91 captures such as `lot96-fair-1016`, `lot96-vendor-1046`, and `home-1002-after-portal`) and naturally decay back to none once ~15 paused periods (~61 s) refill the circular history.
   - `NeedsTrend` and `Hud::step_needs_trend` already implement this exact 1.91 cadence on timed frames (`clock_us > 0`) while keeping `clock_us == 0` still frames deterministic (preventing synthetic arrows on single-frame ratchet renders). Added regression coverage in `needs_trend_samples_while_paused_on_timed_frames_and_stays_silent_on_still_frames`.
2. **Post-return funds display (`0x4fc6cc`, `0x428843`, `0x42833b`, `0x4f23c2`, `0x53aeb4`–`0x53af96`, post-return home ratchet scene).**
   - Disassembly explains why the 1.91 post-return home capture displays unlit green `§0` even though the simulation state already holds the household's real funds:
     - Returning home (`0x4fc6cc`) invokes `UnloadHouse` (`0x428843` -> `0x428041(0)` -> `0x42833b`), which calls `0x46d8dc(0)` and starts the two-phase 450 ms funds-box flash (`0x53aeb4`) with pending string `"$0"`.
     - Loading the home lot (`0x4f1ae9`) takes longer than 900 ms of wall-clock disk I/O. Phase 1 expires and writes `"$0"` into the funds button (`0x53af9f`–`0x53afb0`). When `0x4f23c2` subsequently restores the real household funds and raises flag `0x4000` (`0x4ceceb`), Phase 2 has already expired (`0x53af7b`–`0x53af96`), which clears cyan highlight, resets state to 0, and clears flag `0x4000` (`and byte [ebp+0x11], 0xbf`) without copying the updated funds string into `[esi + 0x108]`, stranding `"$0"` on screen until the next budget mutation.
   - **Decision:** Do **not** emulate this native wall-clock I/O race bug; displaying the household's real funds immediately on return is strictly preferable for players (and the post-return home ratchet scene already matches at `panel 99.68%`).
3. **Player camera rotation and `Lot::rotate_view` (`0x4a7dfe` -> `0x4a7f9b` -> `0x4b1bda`).**
   - `0x4b1bda` (`HouseView::RefreshAllPeople`) has exactly two callers in 1.91: `0x4a7f9b` (`HouseView::SetRotation`) and `0x4cee7f` (Live pause), filtering visible people against `[house_view + 0x18]` (active floor level).
   - Every player rotation path in `sims-game` (HUD rotate buttons, `,`/`.` keys, `Move::Rotate(_)`) flows through `Game::move_camera` (`crates/sims-game/src/game/pointer.rs`), which updates `self.view.camera.rotation`, syncs `self.lot`, and calls `refresh_visible_people_for_view()` at the active `self.view.camera.level` (bypassed in co-op, where `NetCommand::SetCameraRotation` keeps peers deterministic).
   - Added `Lot::rotate_view_at_level(&mut self, rotation: u8, level: i8)` (`crates/sims-vm/src/boot.rs`) matching `[house_view + 0x18]`, with `Lot::rotate_view` delegating to `VIEW_LEVEL`.
   - Fixed a latent restore ordering bug in `Game::restore` (`crates/sims-game/src/game/commands.rs`): `self.lot_shape` is now rebuilt from the restored world *before* applying the saved view rotation loop so `native_zoom_or_rotate` always uses the restored lot's dimensions.

## Ratchet Verification (Before / After)

All 28 baseline scenes pass with **0 lowered floors** and strictly raised floors on both improved scenes:

| Scene | Metric | Before | After | Delta |
| --- | --- | ---: | ---: | ---: |
| `pie-open-a` | `frame` | 99.46% | 99.69% | +0.23% |
| `pie-open-a` | `surface` | 99.38% | 99.62% | +0.24% |
| `pie-open-a` | `objects` | 99.13% | 99.64% | +0.51% |
| `pie-open-a` | `people` | 94.05% | 100.00% | +5.95% |
| `panel-job` | `frame` | 99.27% | 99.32% | +0.05% |
| `panel-job` | `panel` | 99.74% | 99.99% | +0.25% |

All other 26 baseline scenes retain their exact frame hashes and floors with 0 regressions.

## Remaining Diffs Audited and Explained (Non-Bugs)

- **Historical dirty-rect grass dither parity bands (`0x49da59`):** Several scenes (`pet-dog-near-1`, `pet-dog-near-3`, `panel-job`, `panel-house`, `panel-needs-exact`, `pie-open-a`) contain razor-sharp horizontal/vertical grass dither parity bands left behind in 1.91's backbuffer by earlier dirty/scroll rectangles whose clipped bottom edge (`(clipped_y + clipped_height) & 1` at `0x49da59`) had odd parity. Full-frame renders draw uniform parity.
- **Prior pointer-hover highlight in `panel-job` and `panel-house`:** In the original capture sequence, the preceding pie-menu interaction left object `+0x114` bit 0 (`+0x620` pointer palette) active on a background object when the cursor moved straight onto the HUD strip until a later lot hover cleared it. Single-scene ratchet replays intentionally exclude prior pointer-on-object hovers.
- **Timed HUD effects on `clock_us == 0` still frames:** Unlit funds-box cyan flash (`lot96-vendor-1046`, `pet-groceries`) and unpopulated `cWinDeltaMeter` trend arrows (`lot96-fair-1016`, `lot96-vendor-1046`, `home-1002-after-portal`, `pie-open-a`) are expected consequences of deterministic `clock_us == 0` still-frame captures.
