# Boot and lot load: a kept directory table, a link work queue, lot prices read once

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-content/src/index.rs`: `Directory` keeps its file table.
    `Entry::resource` replaces five copies of the same match.
    `files_by_key` filters by suffix and borrows. There is a test for the
    kept table.
  - `crates/sims-content/src/import_wardrobe.rs`,
    `crates/sims-content/src/assets.rs`: callers of `files_by_key`.
  - `crates/sims-vm/src/program/link.rs`: `load_libraries` runs on
    `map_on_threads`, a work queue that keeps input order. There is a test
    for it.
  - `crates/sims-vm/src/lifecycle/{cache,store,enter,base_house,evict}.rs`,
    `crates/sims-vm/src/travel/{store,arrival,edit,frozen_home}.rs`:
    `LotPrices` is read once, next to `Surfaces`.
  - this ADR

No new `unsafe`. No public API changes. The headless House05 and House07
PNGs are bit for bit those of `origin/main`
(`d9e05106…`, `966c99c2…`). The strict sim pins and the five crates'
suites pass unchanged.

## How it was measured

The machine is shared. Its load average ranged from 35 to 150 during
this work, so a single full boot is noisy. Each candidate was first
measured on its own stage, with a throwaway example that is not part of
this change. It ran each stage alone, timed each iteration, and dropped
the first. Runs alternated between builds. Each number is the median of
at least 15 runs. Full boots (`sims-game <install> <house> --png out.png
--ticks 0`) and `bench_cached_enter_lot` (ignored test in
`crates/sims-vm/tests/integration/perf_asks.rs`) confirmed the result.
`samply` (8 kHz, 10 iterations) found the hot spots.

## What changed

1. **`Directory` keeps its file table.** `Directory::table()` gives the
   names in the original's file-table walk order (`file_table::Table`).
   Before, it rebuilt the table from `order` on every call. Walking a
   whole mount calls it once per directory, so that cost little. But
   `files_by_key` reads one directory at a time. The avatar registry and
   the ordered wardrobe call it thousands of times on the same few
   directories, so each call rehashed hundreds of names. Now
   `files_by_key` reads the table through `Directory::table`, a
   `OnceLock<Table>`: built on the first call, kept, and dropped
   (`push_name`) when a new name is added. Replacing an existing name
   (`put`) does not change the order, so the table stays. A walk that
   visits each directory once (`list`, `list_all`, `list_with_dir_keys`)
   still builds a fresh table (`build_table`) and keeps nothing, so a
   mount of many small directories holds no extra tables.

   `files_by_key` now takes the suffix its callers filtered by, and gives
   each name without it. It returns an iterator that borrows the names
   instead of cloning them.
   `Entry::resource` builds a `Resource` from an entry. It replaces five
   copies of the same four-arm match in `list_all`, `list`,
   `list_with_dir_keys`, `files_by_key` and `lookup_by_key`.

2. **Program link uses a work queue.** `link_with_pool` and
   `link_with_base_cache` each split the libraries into fixed chunks, one
   per thread. The global library is much larger than the others, so the
   thread holding it finished last while the rest sat idle. Both now call
   `load_libraries`, which runs on `map_on_threads`: up to eight threads
   each take the next library that no thread has taken yet. Results are
   sorted back into input order, so the libraries and the first error
   reported are the same as before. This also removes the two duplicated
   chunking blocks.

3. **`LotPrices` is read once, next to `Surfaces`.**
   `LotPrices::load` reads `Build.iff` and the floor categories
   (`FootstepFloors::load`). The floor categories mean scanning every
   floor plug-in file again, about 10 ms. Every lot entry, travel arrival,
   edit and frozen-home load did this. Prices depend only on the install
   and its surfaces. So the install cache now reads them at the first lot
   entry and keeps them (`VmInstallCacheInner::prices`, a `OnceLock`, as
   it already does for the ordered wardrobe). Loading the cache opens no
   file it did not open before. Each `StoreRuntime` and
   `CachedTransition` carries the prices next to `surfaces`. The uncached
   runtimes compute them once where they build `Surfaces`. `evict` used to
   compute them separately and then boot a lot that computed them again.
   Now it uses the booted lot's own `architecture_prices`.

   A warm cache now keeps `Build.iff`'s prices and the floor categories
   as it keeps the index and catalog: an install edited after the first
   lot entry needs the cache loaded again, as the cache's docs already
   said and now list. The splice tests compare the cached runtime's
   prices with the uncached runtime's for every case.

   One ordering change: uncached `evict` builds its runtime, and so reads
   the prices, before it can return `LotUnoccupied`. Before, it read them
   right after that check. Results are the same. Only a `Build.iff` or
   `floors.iff` whose read blocks (a FIFO) would now hold up that error,
   as it already held up every lot load.

## Measurements

Stages, median ms (15+ runs, interleaved):

| stage | `origin/main` | this change |
|---|---:|---:|
| avatar registry (`AvatarRegistry::load_with_pool`) | 102.2 | 70.2 (−31%) |
| ordered wardrobe (`load_ordered_wardrobe`) | 89.2 | 62.7 (−30%) |
| program link (`Program::link_with_pool`) | 68.9 | 57.0 (−17%) |
| index, surfaces, footstep floors | 17.9, 11.8, 10.5 | 16.6, 11.3, 9.6 (unchanged) |

Cached lot entry (`bench_cached_enter_lot`, lot 5): 10 interleaved runs,
each the median of that run's best of 7:

| entry | `origin/main` | this change |
|---|---:|---:|
| base house | 76.0 ms (71.9–80.8) | 57.3 ms (55.0–63.6), −25% |
| saved lot | 64.7 ms (61.0–69.6) | 42.1 ms (39.4–44.2), −35% |

Full headless boot (20 interleaved runs, load average 120–150):

| house | `origin/main` | this change | CPU (median) |
|---|---:|---:|---:|
| House05 | 359.6 ms (346.6–367.0) | 329.7 ms (319.8–349.2), −8% | 1718 → 1646 ms |
| House07 | 335.5 ms (324.4–349.6) | 307.5 ms (298.8–321.8), −8% | 1695 → 1621 ms |

The tables above were measured before review. Review made two changes:
one-pass walks no longer keep tables, and the cache reads prices
lazily. The final code was measured again (15 interleaved runs, load
average 115–140, same PNGs): House05
394.1 → 375.1 ms, House07 401.9 → 376.9 ms. Cached entry (8 runs): base
house 76.1 → 55.3 ms, saved lot 63.8 → 41.2 ms.

## Discarded

- **Building every directory's table as names are added.** This gives
  the same order, with no laziness. But `Index::listing` scans whole
  expansion trees to list only their `WallsAndFloors` directory, so it
  built tables nobody read. The surfaces scan got 2.7 ms slower and
  footstep floors went from 12.7 to 15.3 ms.
- **A lazy table that is not kept.** This builds the table once per
  `table()` call instead of once per name. It lost most of the registry
  and wardrobe win, because `files_by_key` asks the same directory again
  and again.
- **Decoding animations on a shared parallel map.** `Animations::load`
  already overlaps the link. Splitting its decode across the pool made
  it slower (58 → 66 ms, 66 → 74 ms), likely because of contention with
  the stage's other threads and worse locality in the archive reads.
  Reverted.

## Left for later (outside this change's crates)

- **Dropping `Game` at exit takes 55–65 ms** of a headless run's ~340 ms
  main thread. Most of that is freeing many small allocations in
  `Animations`, the libraries and `People`. The headless `--png` path in
  `sims-game` could exit without the drop.
- **The first boot still reads the floor categories once more.**
  `boot_preloaded` calls `LotPrices::load` on surfaces that `sims-game`
  built in stage A. Giving the preloaded inputs their prices, or giving
  `Surfaces` the categories its scan already computes (`Scan::categories`),
  needs `sims-game` and struct literals in `sims-ui` and `sims-sim` tests
  to change.
- **`save_and_leave_lot` still computes `LotPrices` from `install_root`.**
  Reusing the lot's own prices would leave the public `install_root`
  parameter unused, so that waits for an API change.

## What would reopen this

A change that adds names to a `Directory` without `add` or `put`, which
would leave a stale table. A change that makes lot prices depend on
anything but the install and its surfaces, such as per-neighborhood
prices.
