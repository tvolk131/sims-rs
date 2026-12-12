# Steady scrolled pan and boot: one floor scan per boot; the pan stays as it is

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-content/src/surfaces.rs`, `crates/sims-content/src/lib.rs`
    (`SurfaceScan`, `Surfaces::build_with_floor_categories_and_pool`)
  - `crates/sims-vm/src/footsteps.rs` (`FootstepFloors::with_plug_ins`)
  - `crates/sims-vm/src/lifecycle/prices.rs`
    (`LotPrices::with_floor_plug_ins`)
  - `crates/sims-vm/src/boot/types.rs`, `crates/sims-vm/src/boot/loading.rs`
    (`PreloadedBoot::surfaces` carries the floor categories)
  - `crates/sims-vm/src/lifecycle/cache.rs` (the install cache keeps them)
  - `crates/sims-game/src/game/opening.rs`
  - a parity check in `crates/sims-vm/tests/interpreter/clip_sounds.rs`
  - this ADR

No new `unsafe`. Pixels, depth, IDs, the pen, drawn rectangles, `Stats`,
`Game::under`, the PNGs of lot 5 and lot 7, and every strict simulation
pin stay bit for bit what they were. This pass looked at two areas:
steady-state scrolled panning, and what is left of the cold boot and lot
load. One change is kept. Every experiment, kept or not, is listed
below with its numbers.

## Method

Everything ran headless. No game window was opened.

- **Pan.** A temporary ignored test (not committed) drives `Game`
  through 480 frames of edge-scroll panning per case. Each frame does
  `hover`, `advance(8_333)`, `edge_scroll(8_333)` and
  `render_counting`, with a pan back every 120 frames. The cases are
  lot 5 at 1024×768 and 1728×1117, Medium and Near, walls Up and Cutaway.
  It prints the mean frame time per case. A runner alternates the two
  binaries in ABBA order for 16 rounds. Profiles were taken with samply
  at 4 kHz.
- **Order bias.** An A/A run of two copies of the same binary, in a
  fixed A-then-B order, read +8% against the second binary on this
  shared machine. With ABBA ordering the same A/A read +1.4%. All
  comparisons below use ABBA.
- **Boot.** `sims-game <install> <lot> --png <out> --ticks 0`, interleaved
  with main's binary. The figures are the median and p25–p75 of 20 or 30
  runs, with process CPU time as well. Load averages were 28–40 on 14
  cores, because other jobs shared the machine, and up to 175 in the
  last boot set.

## Where a scrolled pan frame goes

From a samply capture of the 1728×1117 Near Up pan, main thread:

| Part | Share of the frame |
| --- | --- |
| memmove | 25%: `scroll_pixels` 9.6%, `restore_pixels_from` 11.8%, seeding the censor depth 2.9% |
| people triangle raster (`sims-people`) | 21% |
| HUD | 12.6% (`Frame::draw` 8.8% self) |
| walls | 10.1%, of which `pass_row_buffer` 7.5% (`Colors::write`'s `Vec::retain` 3.2%, `reads_leftovers` 3.3%) |
| objects | 5.3% |
| floors | 3.6% |
| allocator (malloc, free, realloc, `finish_grow`, drops) | 3.4% of the frame. 1.9% is inside `paint_lot_scrolled` (5.4% of it). |

Over 480 frames of edge panning per case, the cache's scroll path missed
its row phase (`scroll_phase`) 0 to 4 times. The other regenerated
commands absorb almost every phase change, so this is not a cost worth
chasing.

## Kept

### One floor scan per boot (`SurfaceScan`)

`LotPrices::load` builds `FootstepFloors`, which scans every floor
plug-in file again to read each pattern's category from its sprite label
(`SurfaceCatalog::floors_with_categories`). The surfaces scan that runs
just before it already computes the same categories (`Scan::categories`)
and threw them away. [The earlier boot ADR](20261211-boot-and-load-perf.md)
left this as an open item: the first boot paid the second scan serially
at the end of `boot_preloaded`. Timed in place, it took 13–28 ms
(median about 20 ms). The install cache also paid it at its first lot
entry.

Now:

- `Surfaces::build_with_plugins_and_pool` returns a named `SurfaceScan`
  (`surfaces`, `floor_categories`, `floor_plugins`, `wall_plugins`)
  instead of a tuple. This removes its two
  `#[allow(clippy::type_complexity)]`.
- `Surfaces::build_with_floor_categories_and_pool` returns the catalogs
  and the categories.
- `PreloadedBoot::surfaces` carries `(Surfaces, FloorCategories)`. Both
  the `sims-vm` boot and `sims-game`'s `Game::open` fill it from their
  one scan.
- `boot_preloaded` builds its prices with
  `LotPrices::with_floor_plug_ins(install, &surfaces, categories)`.
- `VmInstallCache` keeps the categories from the scan that built its
  `surfaces`. Its lazy `prices()` uses them, and still reads
  `GameData/floors.iff` and `Build.iff` only at the first lot entry.

`FootstepFloors::load` keeps a check: it trusts a rescan only when the
rescan's catalog equals the lot's. Here the categories come from the
scan that built the lot's catalog, so for an install whose files do not
change during the boot the check always holds and the categories are the
same. The read order is unchanged: `Build.iff`, then
`GameData/floors.iff`, then (on the uncached paths) the plug-in rescan.
`FootstepFloors::load` and `LotPrices::load` stay as they were for the
uncached runtimes that build their own `Surfaces`.

One thing does change, and only for files edited while the game runs.
The categories are now a snapshot taken by the surfaces scan, not a
second read at the end of the boot. For the install
cache, the snapshot is from cache load rather than the first lot entry.
So a floor plug-in whose sprite label is edited in that window (or a
`GameData/Floors` folder that becomes unreadable) keeps the categories
it had at the scan. Before, the second read could see the change, or
fail and leave the table incomplete. The catalog keys themselves came
from the first scan in both versions. This matches what
[the earlier boot ADR](20261211-boot-and-load-perf.md) already accepted
for the cache: load it again after the install changes.
`Surfaces` and its struct literals in `sims-ui` and `sims-sim` tests are
untouched.

Checks:

- `clip_sounds` asserts four things: both scans that now give
  categories (`build_with_floor_categories_and_pool` and
  `build_with_plugins_and_pool`, the one `Game::open` uses) give the
  same catalogs as `Surfaces::build`; they give the same categories as
  each other; and `with_plug_ins`, given those categories, equals
  `FootstepFloors::load`.
- The splice tests already compare every cached runtime's `LotPrices`
  with the uncached runtime's.

Boot, `--png --ticks 0`, interleaved with main (ms):

| Lot | Runs | main median (p25–p75) | this median (p25–p75) | Wall | CPU |
| --- | --- | --- | --- | --- | --- |
| lot 5 | 20 | 324.3 (314.9–336.6) | 313.8 (309.2–319.6) | −3.2% | −3.3% |
| lot 7 | 20 | 335.1 (321.4–360.0) | 330.6 (321.8–342.1) | −1.3% | −3.4% |
| lot 5 | 30 | 340.4 (327.9–347.2) | 324.1 (316.5–341.6) | −4.8% | −4.0% |
| lot 7 | 30 | 320.7 (317.9–336.1) | 306.3 (301.0–314.9) | −4.5% | −4.2% |
| lot 5 | 30, final code, load 115–175 | 300.6 (288.9–317.0) | 295.6 (280.6–304.2) | −1.7% | −1.1% |
| lot 7 | 30, final code, load 115–175 | 279.3 (271.5–289.0) | 272.7 (264.1–284.2) | −2.4% | −1.4% |

The PNG digests were identical in every run. That wall time includes
55–65 ms of dropping `Game` at exit and the PNG encode. Subtracting that
exit cost, the first 30-run medians put the saving at 5–6% of the boot itself.
The 20-run medians put it at about 2–4%. The last two rows are the
code after review (same work, reads in the old order), measured while
another job pushed the load average to 175. There the gain shrinks to
2–3% of wall time and about 1% of CPU. The win is real, but it sits at
or below the ~5% bar. Timed in place, the scan it removes took 13–28 ms
on the boot's critical path. The
change is kept anyway because it removes duplicated I/O and also makes
the code simpler (a named struct in place of a four-tuple, and two
`#[allow(clippy::type_complexity)]` gone).

`bench_cached_enter_lot` keeps the best of 7 entries, so it does not see
this: only the first cached entry of a session saves the scan (42.2 /
34.6 ms base / saved, unchanged).

## Discarded

- **E1: one flat `copy_within` per buffer in `scroll_pixels`.** When the
  shift is a whole number of rows plus a column offset, the canvas rows
  are contiguous. So one `memmove` per buffer (color, depth, IDs) can
  replace the per-row loop, with the exposed band fixed up afterwards.
  - In a microbenchmark at 1728×1117 the flat copy took about 255 µs
    against about 400 µs.
  - In the pan census, ABBA over 16 rounds, it was **slower**: +4.1% in
    total, and +2.5% to +7.2% for each 1728×1117 case. The likely reason
    is cache reuse: a 7 KB row copy leaves that row warm for the next
    pass, while one multi-megabyte copy per buffer does not. This was not
    measured further.
  - The diff is kept outside the repository. It should not be retried
    without a cache-aware reason.
- **E2: reusing the Painter, LotCommands and ViewDependence scratch
  `Vec`s across frames.** Allocator work of any kind is 3.4% of a pan
  frame, and 1.9% inside `paint_lot_scrolled`. Removing all of it could
  not reach the ~5% bar. Keeping scratch buffers alive between frames
  also adds state that must be cleared correctly. Not prototyped.
- **E3: restoring the cached canvas on two threads
  (`restore_pixels_from`).** In a microbenchmark, two scoped threads
  copied in about 190 µs against 260–350 µs for one. That is about
  0.1 ms of a 2.9 ms frame (~3%). It spawns threads every frame just for
  a copy, and on this loaded machine the spread was larger than the
  gain. Not prototyped in the game.
- **E4: rewriting `Colors::write`'s `retain` and `reads_leftovers` in the
  wall row pass.** Together they are 6.5% of a frame. Even halving them
  stays near 3%, and the wall pass is parity-sensitive. Not pursued.
- **E5: skipping `drop(Game)` at headless exit (`mem::forget`).** This
  would save 55–65 ms, but only on the `--png` path. `Game`'s drop has
  effects: it removes the open-pack staging directory and stops the
  autosave worker and the co-op controller. Leaking it builds in an
  invariant that would break as soon as another drop gains an effect.
- **E6: sharing inline character-file bytes (`Arc<[u8]>` for
  `Resource::inline`).** A profile of `bench_cached_enter_lot` shows
  memmove at 15.6% of an entry. Two of those copies are in
  `Index::add_character_files`: `Entry::resource` cloning each inline
  file into its `Resource` (2.9%), and `scan_inline` copying it into the
  entry (2.3%). The third is the store handing out the files
  (`character_files_in`, `sims-sim`, outside this pass's crates). An
  `Arc<[u8]>` would remove only the first, about 3%, and changes a type
  that every resource reader sees.
- **`StringTable::parse` at boot.** Its byte-wise C-string scan
  (`Reader::cstr`) is 25.6% of its self time, and each entry allocates
  its text and raw bytes. A faster scan needs a `memchr` dependency or a
  change to the public `TextEntry` API, for a function that is a few
  percent of the boot. Not pursued.

Not investigated, on purpose:

- The people triangle raster (21% of a pan frame). It is already tuned,
  and it is among the most parity-sensitive code in the frame.
- HUD caching. It was rejected in an earlier pass.

## What would reopen this

- A faster machine or a quieter benchmark host, where the 2–3% items
  (E3, E6) can be measured apart from noise.
- `sims-sim`'s store handing character files out by reference, which
  would make E6 worth doing alongside it.
- A frame budget where the memmove of the cached canvas
  (`restore_pixels_from` and the censor seed, ~15%) matters. Drawing
  straight into the cached canvas, without copying it into the frame,
  needs the frame and the cache to stop being separate canvases.
