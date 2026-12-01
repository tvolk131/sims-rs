# Terrain Detail and Character Detail Options

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-render/src/{grass.rs, scene.rs, cache.rs, lib.rs, build_preview.rs}`
  - `crates/sims-people/src/{tint.rs, lot.rs}`
  - `crates/sims-game/src/{people.rs, game/drawing.rs, game/special_effect.rs, game/build_mode.rs}`
  - `crates/sims-render/tests/integration/{band_parity.rs, lot_cache_parity.rs}`, `crates/sims-game/tests/integration/{terrain_and_character_detail.rs, perf_part4.rs, main.rs}`
- **Track:** 1.91 VM→UI parity audit, the last P1 item (the Graphics tab's two detail radios).

Public API changes:

- `sims_render::TerrainDetail` (new), `RenderOptions::terrain_detail` (new, default High), `Grass::with_detail` (new; `Grass::new` is `with_detail(.., High)`), `RoofPreviewConfig::lit` (new, default true).
- `sims_people::tint::{MeshDetail, Meshes}` (new); `People::{character_detail, mesh_detail, set_character_detail, open_at_character_detail}` (new).
- `sims_game::Game::{character_detail, mesh_detail}` (new).

Both settings are local drawing state. Neither is read by the simulation, written to a save, hashed, or sent to a co-op peer. `Saved::FORMAT`, `PROTOCOL_VERSION`, the snapshot formats and `crates/sims-game/tests/ratchet.txt` are unchanged. At High (the default) every code path draws exactly as before: the 28 ratchet scenes are identical.

## Decision 1: Terrain Detail

**Option.** The panel keeps the level (0 Low, 1 Medium, 2 High) at `+0x120`; its getter is `0x4e6000` and its setter `0x4e6025`. The setter hands the level to the one terrain object at `[[0x6e48bc]+0x20]`: `0x4c4243` (Low), `0x4c425a` (Medium) or `0x4c4271` (High). Each stores the level and sets the redraw flag at `+0x1e`, which the draw at `0x4ad48c` reads to build the grass again on the next frame.

**What the level sets (`0x49c314`).** The grass renderer's blade fields:

| Level | Blades | Fewest per tile | Most per tile | Scatter (ranks drawn from) |
| --- | --- | --- | --- | --- |
| High | on | 500 | 1200 | 4800 |
| Medium | on | 300 | 800 | 3200 |
| Low | off | — | — | 500 |

The scatter is `max(most × 4, 500)`. A tile's first blade is its variation modulo `scatter − count`, and its blades are that many consecutive ranks of the scatter. The scatter is made from the same seed whatever its length, so Medium draws from the first 3200 ranks of High's 4800, never from new ones. At Low no blade is grown; the ground's colour is drawn as at the other levels.

**Port.** `TerrainDetail::blades` gives the table. `Grass::with_detail` grows the blades from it, and at Low returns the ground with no blades. `RenderOptions::terrain_detail` carries the level to every grass build: the lot draw, the second viewport and the picture-in-picture (`0x4b15d6`, which is not forced to High and uses the one terrain object's level). The grass cache key (`GrassKey`) holds the level, and the Tier-1 and Tier-2 lot cache keys already compare the whole `RenderOptions`, so a change misses both caches and the next frame is drawn again from scratch. Going back to High gives back the High grass to the pixel.

**Forced High.** Three offscreen renders set High around their draw and restore the level after:

- the house thumbnail (`0x4b1ca6`/`0x4b2034`, from `0x4a8363`/`0x4a8372`). The port's `capture_lot_thumbnail` draws with default `RenderOptions`, which is High already;
- a 165×139 render (`0x4b23be`, from `0x4dd1dd`) and a 102×102 render (`0x4b29b5`, from `0x4fe208`/`0x4fe220`/`0x4fe248`), both for the HTML export, which the port does not have.

## Decision 2: Character Detail

**Option.** The panel keeps the level at `+0x124`; its getter is `0x4e606a` and its setter `0x4e6085(v)`. The setter, in this order:

1. For each object in the object list (`[[0x6e48bc]+0x14]`, `+0x84..+0x88`) with a renderable (`vf+0x8c` → `vf+0xac`):
   1. `0x5a1a1c(L)` with `L = v`: if the renderable's stored tint flags `+0xac` (a) or `+0xae` (c) are set and `L` is 0, `L` becomes 1. Each of its meshes takes `L` (`+0x110`, through `0x5d1658`).
   2. `0x5a1a8f(a, b, c)` with the person's flags as they are now: `a = 0x4351ef()` (word 84 or bit 0 of word 68), `b` and `c` bits 0 and 1 of `+0x620`.
2. `0x5d166b(v)` sets the global detail `[0x6d6390]` that a new mesh takes (constructor `0x5d0e4d`).
3. `0x56f28c(v == 2 ? 2 : 0)` hands the level to the roof mesh factory (`[0x6f62cc]`, vtable `0x6714f0`): `0x570be2` walks the roofs it holds (`+4..+8`, `0x108` bytes each) and puts each one's mesh (`+0x104`) at that level through `0x5d1658`. It keeps no level of its own, so a roof built later takes the global, as any new mesh does.
4. The house viewer's `vf+0x48` (`0x4a74dc`) invalidates and redraws (`0x4b0c00(2)`). No model is built again.

**`0x5a1a8f`.**

- All flags clear: each mesh takes the global detail through `0x5d1665`, `+0xc4` loses bit 1 (no blend), and the stored flags are cleared.
- Any flag set: the flags are stored at `+0xac..+0xae`; a mesh at 0 goes to 1; a mesh at 2 blends (`+0xc4 |= 2`) when `a` or `b` is set, and does not otherwise.

The person draw (`0x590c20`) works out the flags each frame and compares them with the graphic's cached `+0xf4..+0xf6` (`0x590ed1..0x590ef2`). When they differ it calls `0x5a1a8f` again (`0x590f14`). A rebuilt model (`0x5857d1`, and `0x58d776` after `0x58a070`) takes the global and re-applies the cached flags.

**What follows from the order.** Step 2 runs after step 1. An untinted person's meshes therefore take the *old* global and keep it until their model is built again, or until their flags change. A tinted person takes the new level at once, at least Medium.

**What the level draws (`0x5d357c`, `0x5d399d`).**

| Mesh detail | Texture stage | Result |
| --- | --- | --- |
| 0 (Low) | `COLORARG1 = TEXTURE`, `COLOROP = SELECTARG1` | the texel as it is, unlit (`0x5d399d` also needs `+0xc4` bit 1 clear) |
| 1 (Medium) | `MODULATE` texture × diffuse | lit as before |
| 2 (High) | `MODULATE` texture × diffuse | lit as before; blends when tinted `a` or `b` |

Medium and High light a person alike. They differ only in the tint blend, and roofs.

**Port.**

- `Meshes` holds each person's detail, their material flags and the flags last drawn. Each loaded model keeps its own `Meshes`, and `People` keeps the global (`mesh_default`).
- `Meshes::set` is steps 1.1 and 1.2.
- `Meshes::draw` is the per-frame compare at `0x590f14`.
- `Meshes::rebuild` runs when the port loads a person's model again for new clothes (its key changes), which stands in for `0x5857d1`/`0x58d776`: the meshes take the global and are tinted again at once with the flags last drawn.
- A Low mesh is drawn with every vertex shade 1, so each texel goes out as it is. The tint blend is taken only at High (`Meshes::blends`).
- `People::set_character_detail` runs the setter. `People::open_at_character_detail` sets the global and builds every model at it; the shell calls it the first time, so a saved Low takes effect when a lot opens.
- The shell runs the setter on every press of the radio (`0x5162cd`) and every preference file read (`0x4e6633`), whether or not the level changed, as the original does: two in a row run it twice, and the second press of the same level moves an untinted model to it. Before anything draws people (a frame, the picture-in-picture) the shell opens them at the radio the first time.
- A person deleted (`0x87`), a saved lot restored and a co-op snapshot replacing the world give new models: their meshes take the global and are tinted when first drawn (`People::object_removed`, `People::models_rebuilt`), even when the port keeps the loaded body because its key still matches.
- The pie menu's head (`0x46242e`) is the person's own meshes at their detail. A Low head is drawn with an ambient of 1, which is the unlit texel.
- The roof preview is lit only at High (`RoofPreviewConfig::lit`): at Low and Medium the setter puts every roof at 0, which draws unlit.

In full daylight a person's light level is 1 and the diffuse is 1, so the three levels draw the same pixels; the difference shows where the light is below 1 (at night, or in a dim room).

**The picture-in-picture.** The setter redraws only the house viewer (`0x4a74dc`: `0x5cdf18`, then `0x4b0c00(2)`). A window that is not live keeps the picture it has (`0x5256b0` draws one only when it has none, or when live), so after a change it still shows the old detail until it draws again. The port does the same. Its next picture, and every live one, uses the current level of both radios.

**Not affected.** The portrait renderer (`0x4e7c0e..0x4e7c3d`) sets detail 0, draws and restores it, under an ambient of 1, so nothing changes. The create-a-family preview also draws under an ambient of 1.

## Interface Effects

The radio's getter is `0x4e5ff2` (`mov al, [ecx+1]`) and its setter `0x4e5ff6`; it is a plain byte that the interface reads. The port already reads it (`GraphicsOptions::interface_effects`, the balloon fade in `hud.rs`). It is outside this decision.

## Tests

- `sims-render` (`grass.rs`): High grows the blades it grew before, checked against fingerprints taken with the code before this change; Medium grows 300 to 800 per tile from High's first 3200 ranks; Low grows none.
- `sims-render` (`lot_cache_parity.rs`, `SIMS_INSTALL`): High → Medium → Low → High misses both cache tiers at each change, each level draws differently, a steady frame hits, and the last High equals the first.
- `sims-people` (`tint.rs`): an untinted model keeps the old detail until built again; a tinted one takes the new level at once (Medium at least) and blends only at High; a rebuilt model is tinted again with the drawn flags.
- `sims-people` (`lot.rs`): a Low mesh draws its texel unlit in a dim room; Medium and High draw alike; a tinted Low is Medium.
- `sims-game` (`terrain_and_character_detail.rs`, `SIMS_INSTALL`):
  - Terrain High → Medium → Low → High through `Options.iff`: each change redraws, the last High equals the first, and the world hash does not change.
  - Character Detail: a lot opened at Low (at night) draws people differently from High; untinted models keep Low after a change to High and tinted ones take High; the world hash does not change.
  - Pressing the radio Medium then Low with no frame between leaves every model at Medium: the setter ran twice.
  - Reading a High preference file again, with the radio at High already, moves the models still at Low to High.
  - Co-op: a peer opened at Low and turned to High has untinted models at Low until the snapshot restore; each of them is there again with the same ID, at High. A peer at Low/Low and a host at High stay in step with equal world hashes.
  - Each test sets High explicitly first, whatever the install's own preference file says.

## Residuals

- **Blade bound growth.** `0x49d248` widens the blades' height bound only while blades are on. The port does not model the bound.
- **The plumb bob at Low.** The bob is an untextured mesh; `SELECTARG1 TEXTURE` with no texture is undefined in Direct3D. The port leaves the bob lit at every level.
- **When a model is built again.** The port rebuilds at its own model reload, which is taken as the moments `0x5857d1` and `0x58d776` run. A difference here would show only for untinted people after a change.
- **Roofs built after a change.** In 1.91 a roof built after the radio moves takes the global, so at Medium a new roof is at 1 (lit) while the roofs from before the change are at 0 (unlit). The port has no per-roof meshes to keep a level on: its roof preview is drawn from the roof shape each time and follows the radio, lit only at High. Matching would need roof mesh lifetimes (built, rebuilt, removed), which the port does not model yet.
- **People not yet loaded** take the global when they load, as a new mesh does.
- **HTML export renders** (`0x4b23be`, `0x4b29b5`) are not ported.
- **Developer cheat** `0x4a57df` also reaches the detail and is out of scope.

## What would reopen this

A harness capture at night with Character Detail Low or Medium that differs from the port, or a Medium terrain capture whose blades differ.
