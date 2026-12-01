# VM memory layout and copy-on-write world fields

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-formats/src/{inline_words.rs, saved_objects.rs, lib.rs}`
  - `crates/sims-sim/src/{world.rs, cow.rs}` and every construction site of `Object`, `Frame` and `World` across the workspace (mechanical)
  - `crates/sims-vm/src/{interpreter.rs, lifecycle.rs, travel.rs, coop.rs, boot/save.rs, autonomy.rs, outfits.rs, objects.rs, people.rs, animator.rs, frame.rs, primitives/{animate.rs, reach.rs, set_to_next.rs}}` and the eleven sites that clear a person word's unknown marker (`World::forget_unknown_word`)
  - `crates/sims-sim/tests/integration/layout.rs` (new), `crates/sims-vm/tests/integration/perf_asks.rs`, `crates/sims-game/src/game/tests.rs` (benches)
- **Follows:** `20261121-vm-tick-and-two-tier-lot-cache-perf.md`, `20261122-perf-part4-vm-routing-and-storage.md` and the PR #599 interactive-tick work (the `Rollback` snapshot and `Arc<LibraryData>`).

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 11. Every type that changed encodes to exactly the bytes it did before (Decision 5), so saves, co-op messages, snapshot stores and `World::hash` are unchanged. Every scenario hash, the 28 ratchet scenes and `crates/sims-game/tests/ratchet.txt` are as before. There is no `unsafe`.

## Context

An interactive tick (`Lot::step` with `asks == true`) clones the whole `World` before it runs, so a dialog can send it back. PR #599 moved the objects out of that clone into a `Rollback` that copies an object only when the tick first writes to it. After that, the interactive tick still cost about twice the headless one. Two things made up most of the gap:

1. **The rest of the world was still deep-copied every tick.** That covered a dozen `BTreeMap`s and `Vec`s (rooms, types, families, animators, routing, person outfits, the suit registry caches), plus the 90 µs suit scan list on a lot whose people had dressed.
2. **Copying an object on write was expensive.** An `Object` was 984 bytes, 696 of them an inline `Option<Person>` that about 98% of objects (everything that is not a Sim) never use. Every object and every frame also held two or three small `Vec<i16>`s (temps, parameters, locals), each a separate heap allocation on every copy, and on every frame push even in a headless tick.

## Decision 1: box the cold records on `Object`

`Object.person` is `Option<Box<Person>>` and `Object.multipart` is `Option<Box<Multipart>>`. `Object` falls from 984 to 280 bytes. `portal` is already an `Option<Vec<f32>>` (one word), so it stays.

serde writes `Box<T>` as `T`, so the encoding is unchanged. Readers use `as_deref()` / `as_deref_mut()` where a `&Person` was named; elsewhere auto-deref covers it.

## Decision 2: inline small buffers for temps, parameters and locals

The new `sims_formats::inline_words::InlineWords` keeps up to 8 `i16`s inline (`len: u8` + `[i16; 8]`) and moves them to a `Vec<i16>` past that. It is 100% safe Rust: an enum of the two representations, never uninitialised memory. It dereferences to `[i16]`, compares and prints (`Debug`) as the slice, and offers the `Vec` operations the VM uses: `push`, `pop`, `resize`, `truncate`, `insert`, `remove`, `extend_from_slice`, `FromIterator`, `Extend` and conversions both ways.

`Object.temps` and `Frame.{parameters, locals}` use it. Temps are always 8 words in a real lot; a frame almost never has more than 8 parameters or locals. `Machine::call`, `enter_as` and `enter_on` now build the arguments straight into an `InlineWords` and the locals with `InlineWords::from_elem`. Pushing a frame with at most 8 parameters and 8 locals no longer allocates for them; a ninth word still spills to the heap, and the object's stack and frame-storage vectors still grow as before.

**Trade-off.** `InlineWords` is 32 bytes against a `Vec`'s 24: the enum cannot use `Vec`'s capacity niche, because the 17-byte inline variant does not fit in the 16 bytes beside it. So `Frame` grows from 64 to 80 bytes and `Object` carries 8 more bytes. That costs a few bytes of `memcpy` against two heap allocations and two frees per frame. A 7-word inline buffer would fit in 24 bytes, but temps are 8 words, so every object would spill.

## Decision 3: no "hot field grouping" by reordering `Object`'s fields

We considered reordering `Object`'s declared fields so the hot ones sit together, and rejected it:

- `Object` is `repr(Rust)`. The compiler already orders fields for size, so the declaration order does not set the layout.
- serde serializes fields in declaration order. Any reorder would change the postcard bytes of every save, co-op message and world hash.

Boxing (Decision 1) is the layout change that pays. Pinning a layout would need `repr(C)` and a hand-written serde order, for no measured gain.

## Decision 4: copy-on-write for the remaining per-tick `World` fields

The rest of what the interactive tick's snapshot cloned is now shared until written:

| Field | New type |
| --- | --- |
| `person_outfits`, `animators` | `CowMap<u16, _>` (paged, per-key copy-on-write) |
| `routing`, `types`, `type_attributes`, `instances`, `next_parts`, `rooms`, `families`, `base_layers`, `translated_bones`, `loaded_indexed_{skeletons, suits, suit_bones, suit_catalogs}`, `made_outfits` | `CowBox<_>` |
| `suit_scan_cache` | `Option<CowBox<Vec<String>>>` |

`CowBox<T>` is an `Arc<T>` that copies on `&mut` access (`Arc::make_mut`). It now also implements `FromIterator`, `IntoIterator` for `&` and `&mut`, and `into_inner`, so most call sites read as before. `CowMap` gained `From<CowMap> for BTreeMap`.

The save and co-op wire structs (`Saved`, `SavedWire`, the co-op snapshot view) take the same types. Their encodings are those of the wrapped values, so the formats do not move. The older `SavedV8..V17` keep plain maps and convert with `.into()` in the migrations. `AvatarCaches` and `HeldGame` (travel) carry the shared values too, so carrying the suit registry across a trip no longer copies it.

The fields left as plain values clone in well under 0.5 µs together (`changed_types`, `person_ticks`, `family_flags`, `skeleton_files`, `order`, `globals`), and most of them change every tick, so sharing them would buy nothing.

**Trade-off.** Code that takes `&mut` to a shared field copies it even if it only reads. That is never worse than before, when every tick copied every field, and it copies at most once per field per tick.

## Decision 5: proving the bytes did not move

`crates/sims-sim/tests/integration/layout.rs` checks each changed type against the old type's postcard bytes:

- `InlineWords` against `Vec<i16>` at lengths 0, 1, 2, 7, 8, 9, 16, 127, 128 and 300 (both sides of the spill and of postcard's one-byte length prefix), including a list that spilled and was cut back. Each round-trips in both directions.
- `Frame` against an `OldFrame` mirror with `Vec` fields, for several parameter and local counts.
- `Object` against an `OldObject` mirror with `Vec` temps and unboxed records, for a plain object and a Sim with a person record, a multipart record and a spilled frame. Each also decodes from the old bytes.
- `Option<Box<Person>>` / `Option<Box<Multipart>>` against the unboxed `Option`s.
- `CowBox`, `CowMap` and `Option<CowBox<_>>` against the plain values.
- A size guard: `Object` ≤ 288 bytes, `Frame` ≤ 80, `InlineWords` ≤ 32.

End to end, the bench and scenario hashes are identical before and after:

| Workload | Hash |
| --- | --- |
| Lot 5, 3,000 interactive ticks | `7480549ff49363a9…` |
| Lot 21, 3,000 interactive ticks | `b3ae69e66f67010a…` |
| Cached lot-5 entry, base | `a8f58f1871964c56…` |
| Cached lot-5 entry, saved | `fc1eeb961f1eba44…` |

The full test suite and `SIMS_RATCHET` (28/28) pass with an unchanged `ratchet.txt`.

## Decision 6: share the install cache's base index

`VmInstallCacheInner.base_index` is an `Arc<Index>`. A neighborhood with no character files shares it outright. Otherwise `Arc::make_mut` copies it once before `add_character_files` splices the characters in, as the old unconditional `clone()` did. `StoreRuntime`/`CachedTransition` (`lifecycle.rs`, `travel.rs`) carry the `Arc`.

**Measured, the copy was much cheaper than estimated.** On the complete-collection install, cloning the 37,926-resource index takes 1.6–1.7 ms, not the 10–15 ms expected. Lot 5 has character files, so its cached entry still pays that copy. A deeper change (`Arc<Path>` resource paths, or a shared base resource list with a spliced overlay) would touch `sims-content`'s public `Resource` type across the workspace for at most 1.6 ms. It is left as a residual.

## Decision 7: live picture-in-picture

The PiP bench (`bench_live_pip_frame_time`) times a 200×200 live window over the 800×600 lot view, rotating the camera every frame. Drawing the window's picture is a second lot render and accounts for nearly all of PiP's cost. The per-frame copy of the picture for the chrome (`draw_pip`'s `picture.clone()`, about 160 KB) and the `Canvas` allocation are below the bench's noise. No change was made; the numbers are below.

## Measurements

All numbers come from release builds of the parent commit (`a50f07691`, "before") and this change ("after"), run against the complete-collection install. The two builds ran in alternation for five rounds plus six more tick-only rounds, on a shared machine with a load average of 50–95. Under that load, medians move by 30–100% between rounds. The table therefore gives each build's best run, which is the least disturbed one. Sizes come from `size_of`.

| Measurement | Before | After |
| --- | --- | --- |
| `size_of::<Object>()` | 984 B | 280 B |
| `size_of::<Frame>()` | 64 B | 80 B |
| `size_of::<World>()` | 1,624 B | 1,192 B |
| `World` clone + drop, lot 5 after 3,000 ticks (380 objects, 3 people) | 51.4 µs | 0.68 µs |
| `World` clone + drop, lot 21 after 3,000 ticks (826 objects, 31 people) | 18.2 µs | 0.60 µs |
| Lot 5, 3,000 play ticks, headless | 17.8 µs/tick | 17.8–18.8 µs/tick |
| Lot 5, 3,000 play ticks, interactive | 35.5 µs/tick | 29.1 µs/tick |
| Lot 21, 3,000 play ticks, headless | 108–110 µs/tick | 108 µs/tick |
| Lot 21, 3,000 play ticks, interactive | 150.7 µs/tick | 140.8 µs/tick |
| Cached lot-5 entry, base (best of 7) | 34.2 ms | 34.1 ms |
| Cached lot-5 entry, saved (best of 7) | 22.7 ms | 23.3 ms |
| Install index copy (37,926 resources, 14 mounts) | — | 1.6 ms |
| PiP bench: frame without PiP | 1.44 ms | 1.38 ms |
| PiP bench: frame with live 200×200 PiP | 2.01 ms | 1.95 ms |
| PiP bench: PiP picture alone | 0.51 ms | 0.50 ms |

What the numbers say:

- **The snapshot is now nearly free.** An interactive tick's `World` clone falls from tens of microseconds to under a microsecond on both lots. After the change, the most expensive fields left are plain ones: `changed_types` (0.3 µs) and `person_ticks` (0.2 µs).
- **Interactive lot 5 costs about 1.6× headless instead of 2×.** The remaining gap is the per-object rollback (residuals). Lot 21's interactive tick drops by about 7%, from 1.4× headless to 1.3×; its cost is dominated by its own simulation.
- **Headless ticks are unchanged within noise.** The larger `Frame` (80 B) costs nothing measurable, because a frame's parameters and locals no longer allocate.
- **Cached entry and PiP are unchanged within noise.** An earlier single run that showed cached entry about 9 ms faster did not hold up when the two builds alternated. The index `Arc` saves its 1.6 ms only for a neighborhood without character files.

Bench and scenario hashes are identical in every run (Decision 5).

## Residuals

Review round 1 (cross-model, read-only) found no P0 or P1 problems. Its P2 findings were fixed in this PR:

- **Registry lookups copied four shared maps.** `RegistryMut` held `&mut` to the contents of the suit-registry maps, so a lookup that found its entry still deep-copied all four. It and `SavedPersonRegistry` now hold the `CowBox`es themselves, and only an insert copies.
- **Replacing an animator copied the old one.** `CowMap::insert` returns the displaced value, which copies it when a snapshot still shares it. The new `CowMap::set` drops it instead, and the per-tick animator and outfit writes (`animate`, `frame`, `animator`, `outfits`) use it.
- **Set To Next mode 4 copied the instance lists on every walk.** It used `entry`, which takes the shared map `&mut`. It now looks the list up first and inserts only when the list is missing.
- **The layout bench could spin forever** if a step failed for any reason other than a dialog. It now panics the way the tick bench does.

Review round 2 found no P0 or P1 problems either. Its findings were fixed in this PR too:

- **An outfit that was already dressed was taken out and put back.** `remove` copied the shared outfit and `set` allocated it a new entry, only for the unchanged-dress check to return at once. Now the check reads the outfit in place first, and only an outfit that will change is taken.
- **Clearing a person word's unknown marker copied the routing state.** Every write to a person data word, and ten other places, removed the word from `routing.unknown_words` through `&mut`, which copies the shared routing state even when the word was never marked. The new `World::forget_unknown_word` checks first and is used at all eleven sites.
- **Reach put its animator back with `insert`**, which copies the displaced one; it uses `set` now.
- **This ADR claimed that pushing a frame never allocates.** It now says what is true: parameters and locals no longer allocate up to 8 words each.

Left open:

- **No end-to-end save or co-op encoding baseline from the parent commit.** Review round 1 noted that the byte-identity proof is per type (Decision 5) plus the unchanged world hashes, which cover `World`'s postcard encoding and so every object and frame. `Saved` and the co-op snapshot view are not compared byte for byte against bytes written before this change. The save and co-op round-trip suites pass unchanged, and every changed field type is proved against its old encoding, so a difference would need a field whose type was not changed to encode differently. A golden-bytes save fixture from the parent commit would close this.
- **The install index is still copied once per cached entry with character files** (1.6 ms, Decision 6).
- **The interactive tick still costs more than the headless one.** What remains in the profile is per-object rollback bookkeeping (`Rollback::count_down` / `CowMap::get_mut_sharing`, about 4% of an interactive tick), copying the objects a tick writes to (`Arc::make_mut` on `Object`, about 2.3%), and dropping the snapshot (about 4%). Shrinking those means tracking writes per field rather than per object, which is a larger design change.
- **Other `&mut`-for-reading paths on shared fields.** Decision 4's trade-off still applies wherever code takes a shared field `&mut` and then only reads it. The two review rounds found and fixed the ones on per-tick paths; the rest run at load or on rare events.
- **`InlineWords` is 8 bytes larger than a `Vec`** (Decision 2).
- **PiP copies its 160 KB picture once a frame** for the chrome (Decision 7). It is below the bench's noise, so it was left alone.
