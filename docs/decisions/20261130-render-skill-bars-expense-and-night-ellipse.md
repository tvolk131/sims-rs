# Person headlines (skill-progress bars), DGRP luminous flag, and overhead money-box parity

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/primitives/{headline.rs, ui_effect.rs}`, `crates/sims-vm/src/lib.rs`, `crates/sims-vm/tests/interpreter/headline.rs`
  - `crates/sims-render/src/{assets.rs, scene.rs, lib.rs}`
  - `crates/sims-game/src/{hud.rs, game/drawing.rs, game/ticking.rs, game/tests.rs}`
  - `crates/sims-game/tests/ratchet.txt`
- **Track:** Visual ratchet parity wave — floating skill-progress bars over Sims, DGRP luminous sprites at night, and verification/Tier-2 parity of overhead money boxes.

Public API changes:

- `sims_vm::HeadlineIcon` (`Sprite(u16)` / `Picture(u32)`) and `sims_vm::UiEffectEvent::{Headline, HeadlineStep}`;
- `sims_render::Part::{luminous, legacy_no_depth}` (DGRP sprite flag bit 2, `0x04`, and legacy `SPR#` color-only draw flag);
- `sims_render::{HeadlineSprite, HeadlineIconDraw, HeadlineDraw, draw_person_headline}`, `sims_render::Assets::{headline_sprite, headline_picture}`, and `sims_render::LotCache::last_restore_was_partial`;
- `sims_game::hud::Hud::{show_headline, step_headline, prune_headlines, person_headline_for_draw}`.

No snapshot, store, save, envelope, or co-op wire format changes. Like overhead money boxes and live motive trends, headline presentation state is intentionally transient HUD state and is not persisted in house saves, co-op snapshots, or `World::hash()` (a peer joining or resyncing mid-headline stays clear until the next `Set Balloon/Headline` call, without affecting simulation determinism).

## Result

| scene | frame | surface | objects | people | panel |
| --- | --- | --- | --- | --- | --- |
| `night-interior-1` | 99.71% → 99.90% | 99.85% → 99.88% | 98.63% → 99.90% | 59.22% | 99.99% |
| `pie-open-a` | 99.28% → 99.46% | 99.35% → 99.38% | 97.88% → 99.13% | 94.05% | 99.97% |
| `panel-job` | 99.01% → 99.17% | 99.48% | 96.33% → 97.55% | 21.76% | 99.74% |
| `panel-house` | 98.88% → 99.05% | 99.07% | 96.32% → 97.53% | 99.79% | 99.99% |
| `panel-needs-exact` | 99.17% → 99.34% | 99.05% | 98.43% → 99.68% | 70.00% | 99.99% |

All other 23 ratchet scenes keep identical hashes and floors. Zero floors lowered across all 28 scenes.

## Decision 1: Person headlines and floating skill-progress bars (`0x44b724` → `0x45a07b` → `0x4380f3` → `0x4c2daa`)

### Diagnosis

Floating skill-progress bars in 1.91 are not a separate UI widget; they are Set Balloon/Headline (opcode 41, `0x44b724`) kind 9 (`KIND_SPRITES[9] = 800`, `SPR# 800..829` in `GameData/Sprites.iff`), set with backdrop code `3` (none) and option bit 8 (`always_visible = true`, so they render even over unselected Sims). `sims-vm` already tracked headline priority and duration in `World::headlines`, but discarded the presentation fields (backdrop, icon sprite/picture, overlay, `always_visible`, and 12-tick frame animation) and `sims-render` did not load `GameData/Sprites.iff` or draw person headlines.

### Implementation

1. **VM presentation events (`crates/sims-vm/src/primitives/{headline.rs, ui_effect.rs}`):**
   - `set_headline` (`0x44b724`) emits `UiEffectEvent::Headline` whenever an active headline is installed, carrying the resolved backdrop (`0x416bc5`: `100..=102` or `0`), `HeadlineIcon`, cross overlay (`103` when option bit 9 is set), `always_visible` (option bit 8), `frames`, initial `frame`, and `step` (`+1`, or `-1` with initial `frame = frames - 1` when option bit 10 is set, matching `0x46dfb5`). Priority rejections, clears (`duration == 0`), and early exits emit nothing.
   - `count_headline` (`0x46e004`) emits `UiEffectEvent::HeadlineStep` whenever an active headline remains nonzero (including indefinite duration `-1`).
2. **HUD state (`crates/sims-game/src/{hud.rs, game/ticking.rs}`):**
   - `Hud` mirrors active headline presentation state in `headlines: BTreeMap<u16, ShownHeadline>`, keyed by object ID and guarded by object GUID and `world.headlines` membership (`prune_headlines`, `clear_overheads`, `forget`).
   - `Game::keep_ui_effects` applies `Headline` and `HeadlineStep` in emission order and filters `HeadlineStep` out of the bounded `self.ui_effects` external queue so per-tick animation steps cannot evict other UI effects.
3. **Headline sprite/picture loading and Z-buffered draw (`crates/sims-render/src/{assets.rs, scene.rs}`, `crates/sims-game/src/game/drawing.rs`):**
   - `BaseAssets::load` optionally loads the headline sprite archive; `Assets::headline_sprite` decodes legacy `SPR#` v502 (preserving horizontal `left` origin from `0x4c19b1`) with `SPR2` fallback (preserving per-pixel depth bytes, matching `0x4c8e0d`), and `Assets::headline_picture` resolves kind-7 person portraits (`BMP_ 2005`/`2006`, `0x4e915d`, falling back to resizing other character `BMP_` portraits `2006`/`2005`/`2004`/`2002`/`2001`/`2000` to `16×16`/`32×32`, and regenerating live via `People::render_speech_portrait` / `sims_people::caf_preview::render_portrait` for Sims on the lot whose character file lacks stored portrait `BMP_` chunks) and object catalog bitmaps (`BMP_ (catalog_id + 2000)` / `+ 4000`, `0x4cc3b9`, resolving multi-tile lead `OBJD`s, falling back to the catalog thumbnail `BMP_ catalog_id` with `(0, 0)` color-key transparency or rendering the lead `DGRP` at `DEFAULT_DIRECTION` onto a transparent `16×16`/`32×32` canvas — equivalent to native `9000`/`9001` solid-white speech templates inside a speech/thought balloon while keeping backdrop-less balloons transparent). All decoded and regenerated kind-7 pictures are quantized through 16-bit RGB565 (`quantize565`, `0x4ded4a`); `headline_picture` caches only resolved hits and evicts/reloads the target resource's cached `Iff` once on a miss so newly written `BMP_` chunks recover immediately.
   - `draw_person_headline` runs inside the person draw callback right after held objects and before the person's 3D mesh (`0x45a07b..0x45a100` → `0x4380f3..0x4384ab`):
     - Skips far zoom (`zoom == 1`, `0x43811d`), hidden people (`data[34] != 0`), and unbound `HEAD` `"Top"` attach points, while reusing the person pass's floor visibility decision (`0x4ab611..0x4ab62b`) so visible upstairs Sims (e.g. via person word 40) keep their headlines.
     - Projects `attach.head_top` with `z_offset = 2.0` (`0x459713`), applies depth bias `-65` (`[0x6c439c]`, `0x45a0b7`), centers horizontally via `screen[0] - (4 << zoom) + OBJECT_COLUMN`, and draws backdrop → icon → overlay at full light (`0x43817f`):
       - Legacy `SPR#` layers apply `left` (`0x4c19b1`) and upright per-row depth `depth.stand(anchor, cy)` (`0x4c2daa` → `0x49a5d3`), testing `row_depth <= canvas.depth[idx]` (`0x4c2f88`) and writing color and depth.
       - `SPR2` layers dispatch per-pixel sprite depth `depth.sprite(anchor, z)` (`0x4c724b` → `0x4c1a0c` → `0x4bbbe4..0x4bbc7d`), skipping depth byte `255` and 5-bit alpha `0..=7` (`< FAINT`), blending translucent pixels via `blend565`, and writing depth for every passing pixel.
       - Kind-7 pictures center at `(32, -36)` (Near) / `(16, -18)` (Medium) minus `(w / 2, h / 2)` (`0x438324..0x438394`), test `row_depth <= canvas.depth[idx]`, quantize to RGB565, and write color only (`0x49b994`).
   - Returned tight pixel rects are appended to `cur_dynamic_rects` (and thus `cur_restore_full_rects` for Tier-2 partial restore and `present_damage`), and when censoring is active, headlines also write into `censor_canvas` depth to match 1.91's software depth buffer.

Unmasked comparison on the skill-progress bar regions in both `pie-open-a` and `night-interior-1` (including foreground balustrade occlusion) matches 1.91 with **0 pixel mismatches**.

## Decision 2: DGRP sprite luminous flag (`s.flags & 4`, `0x4c1b30` / `0x4c72c9` → `0x4b4499`)

### Diagnosis

Across all five night ratchet scenes (`night-interior-1`, `pie-open-a`, `panel-job`, `panel-house`, `panel-needs-exact`), an animated indoor object rendered a dimmed night-tinted oval/glow whereas 1.91 drew pure un-dimmed colors (`[0, 0, 0]` black and full-intensity highlights). Disassembly of the SPR2/SPR# draw helpers (`0x4c1b30`, `0x4c72c9`) and light getter (`0x4b4499`) showed that DGRP sprite flag bit 2 (`flags & 4 != 0`) sets `[ctx + 0x34] = 1` (luminous / full-light), causing `0x4b4499` to return `1.0f` and bypass both room lighting and the night `0.8` brightest cap, while `Blocked` (`+0x38`) and `Pointed` (`+0x35`) palettes still take precedence (`0x4c1b4e..0x4c1bc9`). `sims-render` previously read only `flags & 1` (`flip`) and ignored bit 2.

### Implementation

- Added `Part::luminous: bool` populated from `s.flags & 4 != 0` in `load_group_cached`, for both `SPR2`-backed and legacy `SPR#`-fallback DGRP parts. Legacy `SPR#`-fallback parts preserve their horizontal `left` origin (`0x4c76d1`) and set `Part::legacy_no_depth = true` so `Painter::objects` dispatches them via color-only `LegacyColorSprite` (`0x4c27c6`) without depth testing or inventing flat Z.
- In `Painter::objects`, promoted `SpriteShading::Flat(_)` to `SpriteShading::Flat(Light::FULL)` when `part.luminous` is true, leaving `SpriteShading::Blocked` and `SpriteShading::Pointed` intact.

Unmasked comparison across all five night scenes matches 1.91 with **0 mismatches** on both the luminous ellipse and the luminous glow above it.

## Decision 3: Floating expense text (`pet-groceries`) verification and Tier-2 parity

Auditing `pet-groceries` against the 1.91 reference capture confirmed that floating overhead money boxes were already ported in `docs/decisions/20261130-overhead-money-box-and-zodiac-sign.md` (`sims_ui::overhead`, `UiEffectEvent::Overhead`, `Hud::draw_overheads`), and the rendered `$10` box over the Sim matches 1.91 with **0 / 391 pixel mismatches**. The remaining panel difference in `pet-groceries` is the live funds-box change flash, which `docs/decisions/20261130-ratchet-scenario3-house69-pet.md` (Decision 4) documents as already implemented (`FundsFlash`) and intentionally unlit on still frames (`clock_us == 0`) because static ratchet captures carry no per-frame millisecond clock.

To guard both floating features against incremental-restore regressions, we added byte-for-byte Tier-2 partial-restore parity tests (`color`, `depth`, and `ids()`) covering appearance, tick movement, and disappearance of both floating skill-progress bars and floating overhead money boxes.

## Verification

- `sims-vm`: synthetic interpreter tests covering `UiEffectEvent::Headline` fields (skill bars, backdrops, cross overlay, reverse animation, catalog picture, priority/clear/early-exit silence) and `UiEffectEvent::HeadlineStep` across positive and `-1` durations.
- `sims-render`: synthetic unit tests covering DGRP `flags & 4` decoding (both `SPR2` and legacy `SPR#` fallback), `SPR#` v502 `left` origin and `SPR2` depth preservation, kind-7 person portrait and object lead-OBJD `BMP_` resolution, luminous full-light rendering at night with `Blocked`/`Pointed` override precedence, and `draw_person_headline` zoom-1 skip, legacy/SPR2/kind-7 depth occlusion, equal-depth layer stacking, upstairs visible Sim (`level = 2` on `camera.level = 1`), and hidden/unbound suppression.
- `sims-game`: synthetic `ShownHeadline` 12-tick animation/visibility/kind-7 unit tests, open-pack `keep_ui_effects` filtering + same-tick overwrite + co-op clear/step/recreate + verified Tier-2 partial restore parity, and install-backed Tier-2 partial-restore parity (`LotCache::last_restore_was_partial`) proving standalone headline color+depth drawing, steady `present_damage` coverage on headline removal, standalone overhead drawing, exact 1-tick VM expiry with Tier-2 partial restore, live 16×16/32×32 speech portrait regeneration, and zero stale pixels.
- Full 28-scene visual ratchet (`ratchet.txt`): 5 night scenes strictly improved, 23 unchanged, 0 floors lowered.
