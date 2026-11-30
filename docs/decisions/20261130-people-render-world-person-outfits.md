# Render people directly from `World::person_outfits` and preserve empty-appearance accessories

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-content/src/{assets.rs, people.rs}`
  - `crates/sims-sim/src/{lib.rs, world.rs}`
  - `crates/sims-net/src/protocol.rs`
  - `crates/sims-vm/src/{boot.rs, boot/save.rs, both_ways.rs, coop.rs, objects.rs, outfits.rs, people.rs, primitives/change_suit.rs, primitives/ui_effect.rs, travel.rs}`
  - `crates/sims-people/src/{appearance.rs, house.rs, lot.rs, suit.rs}`
  - `crates/sims-people/tests/integration/lot.rs`
  - `crates/sims-game/tests/ratchet.txt`
- **Track:** Game parity wave.
- **Follows:**
  - `sims-vm::outfits::dress_person` (`0x58a178` / `0x58a1ed` full 61-suit jump table and `0x591a52` load binding into `World::person_outfits`).

Public API and schema changes:

- `sims_content::{canonical_catalog_location, Resource::canonical_location}`, `sims_content::assets::Assets::{location, find_location, read_location}`, and `sims_content::People::eager_suit_catalogs`;
- `sims_sim::{BoundSlotMeta, PersonOutfitMeta}`, `World::loaded_indexed_suit_catalogs`, `BoundSlot::{order, catalog}` (`#[serde(skip)]`), `PersonOutfit::{initialized, next_attachment_order, next_order, meta, apply_meta}`;
- `sims_vm::boot::save::FORMAT` bumped `14 -> 15` (with deterministic `v14 -> v15` migration), `sims_net::PROTOCOL_VERSION` bumped `7 -> 8`, and travel envelope bumped `9 -> 10` (preserving `v1..=9` decoders unchanged);
- `sims_people::appearance::{person_outfit_is_authoritative, person_outfit_ordered_slots, person_outfit_parts, load_appearance_live, builtin_material_rgba}`, `Outfit::{from_person_outfit, with_accessories, with_saved_extras}`, and `Body::{load_lenient, load_lenient_live}`.

There is no change to `sims_sim::SNAPSHOT_FORMAT` (`World::encode` format 32).

## Decision 1: Drive `sims-people` directly from `World::person_outfits`

Previously, `sims-vm::outfits::dress_person` (`0x58a178`) already resolved all 61 native suits (`0..=60`), variants (`data[21]`), hand states (`data[22..23]`), `body_alt` secondary body parts, head swaps, and bound accessories into `World::person_outfits[&id]`, while `sims-people` (`People::update` in `lot.rs` -> `suit::dress`) ignored `World::person_outfits` and ran a separate resolver that only handled `{0..=5, 17, 18}` and fell back to everyday clothes for suits `6..=16` and `19..=60`.

`People::update` now treats `World::person_outfits.get(&id)` as authoritative whenever `person_outfit_is_authoritative` is true — that is, whenever `initialized` is true (including deliberately empty live state after `cTSPerson::Read`, `GROWN` load skipping serialized attachments, `cTSPerson::Reset`, or removing the last live accessory), `last_dressed != [-1; 4]`, or any attachment slot (`body`, `body_alt`, `extra_left`, `extra_right`, `head`, or `accessories`) is bound:

- **Live attachment order (`0x599427` / `0x583559`):** Each `BoundSlot` records a monotonic `order` allocated on successful bind in `cTSPerson::Read` (`0x591a52`), `cTSPerson::Dress` (`0x58a178`), and `ChangeSuit` (`0x58d88f`). `person_outfit_ordered_slots` sorts stably by `order`, matching `0x599427` append-on-attach and `0x583559` detach-replaced semantics (so rebinding a head after attaching overlapping headwear places the new head after the headwear, matching `0x462290`), while `order == 0` on migrated or hand-built fixtures preserves `cTSPerson::Read` canonical order.
- **No sentinel filtering on live slots:** `0x583559` looks up every non-empty suit name byte-for-byte via `0x5a044d`, so a registered lowercase `"none"` appearance bound by the VM is honored on both lot bodies and pie-menu heads. `names_a_part` sentinel filtering (`""` / `"NONE"`) remains only on raw fallback strings.
- **Canonical VM catalog resolution:** `sims-content::People::eager_suit_catalogs` and `World::loaded_indexed_suit_catalogs` track the canonical lowercase `/` catalog location (`canonical_catalog_location`) for every eager and runtime `.ndx`-loaded appearance so co-op peers with case-varied install filenames (`Custom.cmx` vs `custom.cmx`) hash identically. `BoundSlot::catalog` carries that identity into `Body::load_lenient_live` (`load_appearance_live`), which loads strictly via `Assets::read_location` (covering all VM-mounted folders including `GameData/cmx*`, `People1/2`, `Accessories1/2`, `TemplateNPCs`, and custom providers) and reports missing known catalogs explicitly rather than silently falling back.
- **Cache invalidation:** `Key` in `lot.rs` tracks `OutfitKey::Authoritative(Vec<LiveSlotKey>)` (in live attachment order, keyed on `(suit, texture, catalog)`) vs `OutfitKey::Fallback { appearance, accessories, suit }` alongside `(guid, written)`. Accessory-only and initialized-empty live outfits stay on the authoritative path. Non-visual metadata (`last_dressed`, `workwear_cache`, `has_head`) does not spuriously invalidate the cached `Body`.
- **Placeholder fallback:** Only when `World::person_outfits` has no entry for `id` (raw snapshots, standalone viewers) or holds an uninitialized empty `PersonOutfit::new()` placeholder (`!initialized && last_dressed == [-1; 4]` and no bound slots) does `People::update` fall back to `self.dress` / `resident.outfit`.
- **Pie-menu 3D head parity:** `People::pie_head`, `People::pie_head_in_viewport`, and `sims-game`'s animated pie-head renderer all read from `People`'s cached `Body`, so costume head swaps and attachment ordering automatically apply to the pie-menu head.

## Decision 2: Per-slot, per-binding, and built-in material resilience (`0x583559`, `0x595629`, `0x599955`, `0x599e87`, `0x5d1486`, `0x5d41db`)

Decompiling `Sims.exe` confirmed that `0x583559` (slot attachment), `0x595629` (appearance binding loop), `0x599e87` (texture override lookup), `0x599955` (texture selection), `0x5d1486` (material lookup), and `0x5d41db` (case-sensitive built-in materials) handle failures per slot and per binding:

- An unresolved appearance skips only that slot; a missing bone or mesh skips only that binding; duplicate valid bindings are each appended (`0x595629`).
- `0x599e87` splits the texture string on the first `=` (`0x3d`) and checks case-sensitive substring containment against the mesh name (`0x4558a0`). `0x599955` selects that non-empty override when matched, or else the mesh's own texture (when empty, `0x5d1486` selects built-in `"default"`).
- `0x5cfeda -> 0x5d41db` resolves case-sensitive built-in untextured materials (`"default"`, `"Flesh"`, etc.) BEFORE any BMP lookup, and when a selected bitmap is missing `0x5d1486` falls back to built-in `"Flesh"` (never back to the mesh's default texture when a matched override fails) while keeping the mesh attached.

`Body::load` remains strict for direct callers, while `Body::load_lenient` and `Body::load_lenient_live` mirror `0x583559` / `0x595629` / `0x599955` / `0x5d1486` / `0x5d41db` for `People::update`, returning `Err` only if the skeleton fails to load or every attempted part fails.

## Decision 3: Saved-record fallback completeness (`body_alt` and empty-appearance accessories)

- **Empty `appearance[0]` extras & accessories:** Spawned and traveling visitors often have an empty saved `person.appearance[0]`. Both `Cast::residents` / `Cast::residents_in` (`Outfit::from_body_strings` + `Outfit::with_saved_extras`) and `suit::Clothes::wear` now preserve both saved `body_alt` (`appearance[2..4]`) and renderable `person.accessories` independently of `appearance[0]`.
- **Saved `body_alt` (`appearance[2..4]`):** `Outfit::from_person` includes saved `appearance[2..4]` in `cTSPerson::Read` order (`[0..2], [2..4], [4..6], [6..8], [8..10]`), and `Clothes::wear` constructs slots explicitly so a generated workwear `extra` replaces saved `body_alt` without duplicating it while a suit without `extra` preserves saved `body_alt`.

## Ratchet Impact (28 scenes)

23 of 28 scenes remain bit-for-bit identical; 5 scenes changed:

- **First lot-21 near date scene:** `frame` `99.87% -> 99.88%`, `people` `99.09% -> 99.65%` (+0.56%; live `data[22..23]` hand poses from `World::person_outfits` now match 1.91).
- **`lot96-fair-1016`:** `frame` `99.82% -> 99.83%`, `people` `65.11% -> 66.49%` (+1.38%).
- **`home-1002-after-portal`:** `people` `82.84% -> 83.40%` (+0.56%).
- **`lot96-vendor-1031`:** `surface` `99.78% -> 99.80%`, `objects` `99.73% -> 99.83%`; `frame` `99.61% -> 99.57%`, `people` `38.25% -> 32.00%` (net 156 fewer matching pixels, concentrated around the displaced ride-cart accessories that now render for spawned riders with empty `appearance[0]` instead of being invisible, unmasking the un-offset container-slot placement until `0x454ceb` / `0x5921f0` lands in the follow-up PR).
- **`lot96-vendor-1046`:** `surface` `99.88% -> 99.89%`; `frame` `99.45% -> 99.41%`, `people` `25.95% -> 23.67%` (net 194 fewer matching pixels from the same displaced ride-cart accessory).

## Roadmap

- Apply the rotated container-slot animator offset (`0x454ceb` / `0x5921f0`) to `sims-people` person placement in the immediate follow-up PR, and re-measure `lot96-vendor-1031` and `lot96-vendor-1046` once the ride-cart accessories move onto their native container slots.
- Continue closing remaining HUD/presentation parity items against the 28-scene ratchet and 1.91 captures.
