# sims-vm: the install cache splices people through the object cache

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/lifecycle.rs`
  - `crates/sims-vm/src/lifecycle/{cache.rs, store.rs}` (the splice, and
    the order in which reused people load)
  - `crates/sims-vm/src/program/link.rs`
  - `crates/sims-vm/src/lifecycle/tests.rs`
  - `crates/sims-vm/src/lifecycle/tests/{saves.rs, splice.rs}`
  - this ADR
- **Follows:** the `sims-vm` hook that
  [#794](20261204-sims-content-character-splice-catalog-listing-and-r1.md)
  left, and a `sims-vm` residual of
  [#797](20261204-sims-people-held-bones-and-sims-vm-wall-object-sale.md).

No other workspace crate changes, and `sims-game` builds unchanged. The
public API only grows: `VmInstallCache::base_index` and
`VmInstallCache::catalog_with_character_files` are new.
`Saved::FORMAT` stays 18, `SNAPSHOT_FORMAT` 32, `PROTOCOL_VERSION` 12,
`ALBUM_FORMAT` 2 and `COOP_SNAPSHOT_VERSION` 3. The Complete Collection
base catalog still registers 5,282 objects, and
`crates/sims-game/tests/ratchet.txt` is unchanged (28/28).

All addresses are Complete Collection 1.91, read from
`cache/harness-runtime/sims-image-00400000.bin` (base 0x400000).

## Summary

| Item | From | Status |
|---|---|---|
| The install cache's character splice uses `Catalog::splice` | #794 hook | **Fixed** |
| A public splice for callers that hold the cache | this ADR | **Added**; `sims-game` hook below |
| `CanDelete` passes occupied slots under the placement bypass (`0x43544c`) | #797 2.5 | **Kept documented**: not self-contained |

## The character splice (Fixed)

`VmInstallCache` used its own splice, `splice_character_catalog`. It
registered a neighborhood's `Characters` files on their own and built the
whole index whenever a name collided: by lowercase file name, by
qualified name, or with a semi-global the base had not found. It also
built the whole index for any `global.iff`, `work.iff` or `careers.txt`.
Those name tests missed what 1.91's object cache does (#794 lists the
cases), and they built the whole index for names that change nothing.

Now:

- **`cache.rs`.** `VmInstallCache::load` builds the base catalog with
  `Catalog::build_with_splice_base` and keeps the `SpliceBase`. The
  precomputed sets `base_first_by_name`, `base_qualified_names` and
  `base_missing_{unqualified,qualified}_semi_globals` are gone.
- **`store.rs`.** `splice_character_catalog` and its name helpers
  (`spliced_first_by_file_name`, `inserted_first_by_file_name`) are
  replaced by two functions:
  - `with_characters` adds the files to the cached base index
    (`Index::add_character_files`). It returns the range they took, which
    starts at the first resource on or after `characters_mount`, where
    `add_character_files` puts them. With no files it returns the base
    index itself (`Arc` shared) and an empty range.
  - `splice_characters` returns `base_catalog.splice(&splice_base, &index,
    &pool, range)`, mapping its error to `LifecycleError::Lot`. An empty
    range returns a copy of the base catalog, spliced.
- **The fallback** is `Catalog::splice`'s own: when the inserted files
  could change what a later base file registers, it builds the whole
  index (`Catalog::build_with_pool`) and returns `false`. Either way the
  catalog is the whole build's, field for field.
- **Program and people reuse stay keyed to the flag**, as before. Only a
  spliced catalog lets `Program::link_with_base_cache` take the base
  libraries (shifted past the inserted files) and the base people. A
  whole build links and loads everything, as `StoreRuntime::from_snapshot`
  does.
- **People order.** When the base people are reused, the people whose
  winning definitions are inserted are loaded in the order the whole
  load asks for them, not in the order of the inserted definitions. The
  whole load goes by each GUID's first person definition, which for a
  replaced base person is the base one. So when two inserted people fail
  to load, both paths fail on the same one. The old splice built the
  whole index whenever an inserted file's name collided, which made this
  case rarer, but its order was the same.
- **`program/link.rs`.** `link_with_base_cache` now reads the careers
  (when an inserted `work.iff` or `Careers.txt` asks for them) before it
  reports a library's parse error, as `link_with_pool` does. The old
  splice never linked an inserted `work.iff` this way, since it built
  the whole index for one. Now that a `work.iff` splices, a broken
  `work.iff` next to a broken behavior must fail with the same error
  both ways: the `work.iff`'s.

What changes is when the fast path is taken. A person file under the name
of an earlier base object file now splices. `Catalog::splice` knows no
link searched past that file, while the old name test built the whole
index. So do an inserted `Global.iff`, `work.iff` or `Careers.txt`, which
the old splice always built whole for. The global file stays the base's,
and the program reads the careers again for the last two. A person file under a semi-global's name still builds the whole
index, as does a sibling (`<name>.iff.iff`) or a definition that shares a
GUID with a download. The results are the same either way.

`StoreRuntime::from_snapshot_with_cache` is the only caller. It serves
cached lot entry and cached travel, which reaches it through
`VmInstallCache::transition` (`travel/store.rs`, `from_cache`). The
uncached travel base, CAF and boot paths that build a catalog
(`travel/store.rs`, `caf/spec.rs`, `neighborhood_open.rs`,
`boot/loading.rs`) do not use the install cache. They build the whole
index as before.

### Tests (`lifecycle/tests/splice.rs`, installed)

- **Every neighborhood of the Complete Collection** that has a
  `Characters` folder (`TemplateUserData`, `UserData`,
  `UserData2`..`UserData8`):
  - its files splice at the cache's splice point with no fallback;
  - its catalog has at least the base's 5,282 objects (the template
    neighborhood adds none);
  - its catalog equals `Catalog::build_with_pool` of the same index,
    field for field.

  For `UserData`, the whole cached runtime also equals the uncached one
  (`StoreRuntime::from_snapshot`): index length, catalog, global library,
  every library (keys and contents), semi-globals,
  careers, the `labels_hold_no_token` flag, characters, character files,
  people and unresolved people.
- **No character files** share the base index and copy the base catalog.
- **Colliding character files**, each compared with the whole build's
  catalog and with the uncached runtime:

  | Case | Spliced |
  |---|---|
  | A person file named as an earlier base object file | yes |
  | A person file named as a semi-global a link searched for | no |
  | The same person file twice, in two folders (a held key) | yes |
  | A file that opens a sibling (`.iff.iff`) | no |
  | A download's bytes as a person file (shared GUIDs) | no |
  | A person file named `Global.iff` | yes |
  | The base's `work.iff` again, as `WORK.IFF` | yes |
  | A `CAREERS.TXT` | yes |

- `VmInstallCache::catalog_with_character_files` gives the same catalogs
  in each of the cases above.
- **A replaced base person failing** next to a failing new person
  fails on the replacement both ways. Before the people-order change,
  the cached load failed on the new person.
- The base program and base people are cached, so the comparisons
  exercise the reuse paths, not a whole reload.
- **A spliced failure** (a one-byte `work.iff` and a person file with a
  malformed behavior) fails with the uncached load's error, the
  `work.iff`'s. Before the `link.rs` change, the cached load reported the
  behavior's.

The two unit tests of the removed name helpers are removed with them.
The existing integration test
`vm_install_cache_matches_uncached_enter_lot_for_base_saved_and_caf_households`
still compares cached and uncached world hashes for base, saved and CAF
households.

## The `sims-game` caller hook (optional, not done here)

`sims-game` is out of this lane's scope. It builds catalogs outside
`sims-vm` in four places:

- **`game/install.rs` (`InstallAssets::load`)** builds the base index and
  catalog itself, at the same time as `VmInstallCache::load` builds them
  again in another thread. It could instead take
  `vm_cache.base_index()` and `Arc::new(vm_cache.base_catalog().clone())`
  once the cache is loaded. That saves one base build per install load,
  but the two builds would then run one after the other, not in parallel.
- **`game/opening.rs` `load_lot_assets`**, with a cached
  `InstallAssets`, clones the base index, adds the lot's character files
  and builds the whole catalog. It could call
  `vm_cache.catalog_with_character_files(character_files)` instead,
  which splices in about 1 ms rather than 18–26 ms (#794's measurement).
  This needs `InstallAssets` to hold the `VmInstallCache`. It already
  loads one (`vm_cache`).
- **`game/opening.rs` `catalog_with_characters`** and
  **`neighborhood/mod.rs`** (the faces) add a neighborhood's
  `Characters` folder by path (`Index::add_characters`), or the files
  when no base index is held. They could use the same call when a cache
  is at hand.

Each is one call-site change. The catalogs are the same, so no ratchet
scene would move.

## `CanDelete` under the placement bypass (`0x43544c`, kept documented)

Re-read from the binary for this change. The entry checks the placement
bypass and returns at once when it is set:

```
0x435440  cmp dword ptr [0x6e4ad4], 0
0x435447  push ebx / push esi / push edi
0x43544a  mov esi, ecx
0x43544c  jne 0x4354cb        ; return 1
0x43544e  call 0x4352e8       ; CanPickUp
```

Without the bypass it asks `0x4352e8` (CanPickUp), tests data word 43
bit `0x08` (`test byte [esi+0xa0], 8`), and walks the slot records
(`0x24` bytes each, from `+0x130` to `+0x134`) from the last down to
record 1 (offset `(i + 1) * 0x24` for `i` from count − 2 down to 0).
It refuses if any record's object (`word [record+0x10]`) is registered
(`0x40743b`). So with `move_objects` on, 1.91 sells a part whose
slots hold objects.

The port's `delete_check` passes the pickup and delete-flag checks under
the bypass but still refuses occupied slots. Porting the early return is
not self-contained:

- `delete_check` is shared. It decides the Buy tool's sale
  (`Interpreter::buy_sell`, through `can_delete`), the wall sale
  (`sell_wall_object`) and the Buy-mode availability queries
  (`boot/buy_mode.rs`). 1.91's `CanDelete` is one function too, so the
  early return belongs to all of them or none.
- The Buy tool's `Sell` record owns only the sold object. It clears
  `origin.children` (`buy/commit.rs`) because `can_delete` has already
  found the slots empty. With the early return, taking the sold object
  off would still carry what its slots held, since the take-off is
  recursive (`placement/moves.rs`). But the record would lose those
  children's saved placements, and its Undo (`0x48bd45`) and Redo
  (`0x48be4b`) would not replay them. 1.91's Redo Sell takes the whole
  slot tree off through `UserPickup(1)`, as #689 found.
- The wall sale's record would already serve. It keeps the captured
  placement, slot tree included, in `before`, and its Undo puts that back
  whole. The refund needs no change either: 1.91 refunds the sold object
  or group's resale value (`0x43219a`), not its slot children's.

So porting it means the Buy tool's sale keeping its slot tree for Undo
and Redo, with tests for each. That is a Buy-mode change of its own, not
part of this one.

It stays a documented divergence. The test `an_occupied_window_is_not_sold`
(`tests/integration/build_terrain_pool_roof/wall_sale.rs`) pins it. No
installed door or window holds an object in a slot, and no ratchet scene
turns on the bypass.

## Residual: the cache's own load reports errors in its own order

Found in review, and older than this change. `VmInstallCache::load`
reads the install's assets in an order of its own. Sprites, text,
avatar registry and people each load in their own thread, and the
registry must load before any lot opens. The uncached
`StoreRuntime::from_snapshot` reads them in its own sequence. So an
install with two broken files can fail with one file's error in cache
setup and the other's on an uncached entry. For example, a one-byte
`Sprites.iff` and `UIText.iff` give the `Sprites.iff` error in cache
setup and the `UIText.iff` error uncached. Likewise, an uncached entry
reports a person's missing body strings before a broken avatar registry,
which the cache reads first. Successful loads are unaffected, and a
single broken file fails both ways. Matching the order would mean
sequencing the cache's setup like an uncached entry, which this change
leaves alone.

## What would reopen this

- A `Catalog::splice` change in `sims-content`. These tests compare
  against the whole build, so they would catch a drift.
- The Buy tool's `Sell` record keeping its slot tree for Undo and Redo.
  Then `delete_check` can take the `0x43544c` early return.
