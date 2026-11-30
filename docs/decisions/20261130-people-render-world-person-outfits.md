# Render people directly from `World::person_outfits` and preserve empty-appearance accessories

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-people/src/{appearance.rs, house.rs, lot.rs, suit.rs}`
  - `crates/sims-people/tests/integration/lot.rs`
  - `crates/sims-game/tests/ratchet.txt`
- **Track:** Game parity wave.
- **Follows:**
  - `sims-vm::outfits::dress_person` (`0x58a178` / `0x58a1ed` full 61-suit jump table and `0x591a52` load binding into `World::person_outfits`).

Public API changes:

- `sims_people::appearance::{person_outfit_has_base_slot, person_outfit_parts}`;
- `sims_people::appearance::Outfit::{from_person_outfit, with_accessories}`;
- `sims_people::appearance::Body::load_lenient`.

There are no snapshot, store, or save format changes.

## Decision 1: Drive `sims-people` directly from `World::person_outfits`

Previously, `sims-vm::outfits::dress_person` (`0x58a178`) already resolved all 61 native suits (`0..=60`), variants (`data[21]`), hand states (`data[22..23]`), `body_alt` secondary body parts, head swaps, and bound accessories into `World::person_outfits[&id]`, while `sims-people` (`People::update` in `lot.rs` -> `suit::dress`) ignored `World::person_outfits` and ran a separate resolver that only handled `{0..=5, 17, 18}` and fell back to everyday clothes for suits `6..=16` and `19..=60`.

`People::update` now treats `World::person_outfits.get(&id)` as authoritative whenever it has at least one renderable base slot (`person_outfit_has_base_slot`: `body`, `body_alt`, `extra_left`, `extra_right`, or `head` passing case-insensitive `names_a_part`, skipping empty strings and `"NONE"`/`"none"`):

- **Canonical slot order:** `Outfit::from_person_outfit` emits `(suit, texture)` pairs in the order `body`, `body_alt`, `extra_left`, `extra_right`, `head`, then `accessories` (matching `cTSPerson::Read` at `0x591a52` and `Outfit::from_person` / `Clothes::wear`).
- **Cache invalidation:** `Key` in `lot.rs` tracks `OutfitKey::Authoritative(Outfit)` vs `OutfitKey::Fallback { appearance, accessories, suit }` alongside `(guid, written)`. On steady-state frames, `Key::matches` compares the cached `Outfit` against `person_outfit_parts(po)` without heap allocation, immediately reloading the cached `Body` on any suit, variant, hand, `body_alt`, head, or accessory change while ignoring non-visual metadata (`last_dressed`, `workwear_cache`, `has_head`).
- **Placeholder fallback:** When `World::person_outfits` has no entry for `id` (raw snapshots, standalone viewers) or holds an undressed placeholder with no base slots (such as a `GROWN` object before tick 0's frame draw or a `def_flags & 8` type with `suit <= 0`), `People::update` falls back to `self.dress` / `resident.outfit`.
- **Pie-menu 3D head parity:** `People::pie_head`, `People::pie_head_in_viewport`, and `sims-game`'s animated pie-head renderer all read from `People`'s cached `Body`, so costume head swaps automatically apply to the pie-menu head as well.

## Decision 2: Per-slot and per-binding resilience (`0x583559`, `0x595629`, `0x599955`, `0x599e87`)

Decompiling `Sims.exe` confirmed that `0x583559` (slot attachment), `0x595629` (appearance binding loop), `0x599e87` (texture override lookup), and `0x599955` -> `0x5c5f00` (texture registration) handle failures per slot and per binding:

- An unresolved appearance skips only that slot; a missing bone or mesh skips only that binding.
- `0x599e87` splits the texture string on the first `=` (`0x3d`), checks case-sensitive substring containment against the mesh name (`0x4558a0`), and falls back to the mesh's own texture when unmatched.
- A missing texture leaves the mesh attached rather than hiding the entire person.

`Body::load` remains strict for direct callers, while `Body::load_lenient` mirrors `0x583559` / `0x595629` / `0x599955` for `People::update`: missing optional appearances, bones, or meshes are skipped with diagnostics pushed to `problems`, missing override textures fall back to the mesh's own texture or solid grey, and `Err` is returned only if the skeleton fails to load or every part fails.

## Decision 3: Preserve `person.accessories` when `person.appearance[0]` is empty

Spawned and traveling visitors often have an empty saved `person.appearance[0]`. Previously, both `Cast::residents` / `Cast::residents_in` (`Outfit::from_body_strings`) and `suit::Clothes::wear` (in its `unchosen` branch) dropped `person.accessories` on that fallback path. Both paths now append renderable `person.accessories` (`Outfit::with_accessories` and chaining in `Clothes::wear`), ensuring dynamic accessories stay visible whether or not `World::person_outfits` is present.

## Ratchet Impact (28 scenes)

23 of 28 scenes remain bit-for-bit identical; 5 scenes changed:

- **First lot-21 near date scene:** `frame` `99.87% -> 99.88%`, `people` `99.09% -> 99.65%` (+0.56%; live `data[22..23]` hand poses from `World::person_outfits` now match 1.91).
- **`lot96-fair-1016`:** `frame` `99.82% -> 99.83%`, `people` `65.11% -> 66.49%` (+1.38%).
- **`home-1002-after-portal`:** `people` `82.84% -> 83.40%` (+0.56%).
- **`lot96-vendor-1031`:** `surface` `99.78% -> 99.80%`, `objects` `99.73% -> 99.83%`; `frame` `99.61% -> 99.57%`, `people` `38.25% -> 32.00%` (temporary floor dip: the 3D ride-cart accessories attached to spawned riders with empty `appearance[0]` now render accurately instead of being invisible, unmasking the un-offset container-slot placement until `0x454ceb` / `0x5921f0` lands in the follow-up PR).
- **`lot96-vendor-1046`:** `surface` `99.88% -> 99.89%`; `frame` `99.45% -> 99.41%`, `people` `25.95% -> 23.67%` (same temporary container-slot placement unmasking on the newly-rendered ride-cart accessory).

## Roadmap

- Apply the rotated container-slot animator offset (`0x454ceb` / `0x5921f0`) to `sims-people` person placement in the immediate follow-up PR, which will move the newly-rendered ride-cart accessories onto their exact 1.91 track slots and lift `lot96-vendor-1031` and `lot96-vendor-1046` past their prior floors.
- Continue closing remaining HUD/presentation parity items against the 28-scene ratchet and 1.91 captures.
