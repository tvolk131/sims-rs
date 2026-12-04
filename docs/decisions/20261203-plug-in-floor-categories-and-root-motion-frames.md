# Plug-in floor footstep categories and each motion's frame count

*Decided 2026-12-03.*

Two pieces of content the VM read only in part are now kept in full.

## Plug-in floor categories (0x49fd95, 0x4a1463)

A footstep on a floor pattern sounds of the pattern's category (0x4a1463),
which the original's floor catalog keeps in each entry's +0x2c. Until now
only the base game's own file (`GameData/floors.iff`, keys 1 to 29) was
read, so a footstep on any plug-in `.flr` pattern played nothing.

What the original does, read in the 1.91 image:

- 0x4a0744 loads each plug-in file. For pattern number n it looks up the
  `SPR2` with ID n (0x4a0900). That is the same sprite whose presence lists
  the pattern: a missing sprite loses the key and gives no entry. It then
  passes that sprite's label to 0x49fd95, which writes +0x2c (0x4a097b).
  Wall files (0x4c552e) never call 0x49fd95.
- 0x49fd95 tests that the label is not empty, then compares its first byte
  exactly: `C` 3, `H` 0, `M` 1, `S` 2, anything else (lower case included)
  0. It also reads a colour from the following bytes. The colour is used
  to match a pattern when a house's file is missing, and stays unported.
- 0x4a1463 looks the key up in the catalog's map: an entry's +0x2c low
  byte, or 2 for a key the catalog lacks (0x4a148c).

What changed:

- `sims_content::floor_category` is 0x49fd95. The surface scan records each
  listed floor pattern's category against the key it assigns it, in the
  same pass. `SurfaceCatalog::floors_with_categories` returns the floor
  catalog and that key → category table.
- `sims_vm::FootstepFloors` is the table a footstep reads. It has the
  built-in patterns and the plug-in ones, and a `complete` flag. When the
  table is complete, a key it lacks reads category 2, as 0x4a1463 does.
  When it is not, the patterns it lists still sound of their categories,
  and only a key it lacks plays nothing, as every unread key did before.
- `FootstepFloors::load` counts as complete only when two things hold:
  `floors.iff` was read, and the scan's catalog equals the catalog the
  lot's keys came from. Otherwise it keeps whichever of the two it could
  use. `LotPrices::load` builds it.

The categories are not a new field of `SurfaceFile`, `SurfaceCatalog` or
`Surfaces`. Other crates' tests build all three as struct literals, and
this change keeps out of those crates.

The cost of keeping them separate: `LotPrices::load` scans the floor
pattern files once more. That is about 25 to 40 ms on the Complete
Collection, once per lot transition.

Reopen if that cost shows up in a profile: carrying the table beside
`Surfaces` (for example in `VmInstallCache`) would remove the rescan.

On the Complete Collection, the 208 plug-in floor patterns' categories are
127 of 0, 32 of 1 and 49 of 2. These are counted from the files, not
captured from the original's memory (**unverified** against a run).

Two things still keep the port's categories from matching 1.91's:

- **Which label is read.** 0x49fd95 gets its label from the resource
  table entry (0x41cbe8, entry +0x10). In a file with a resource map, that
  label is the map entry's, not the chunk header's. `sims_formats::iff`
  exposes only the chunk header's (`Iff::label_bytes`), and that is what
  both the built-in and the plug-in categories read.
  On the Complete Collection this changes nothing. All 209 floor files have
  a map: the 11 loose ones and the 198 in archives. For all 796 of their
  sprites, the map label's first byte equals the header's. A downloaded
  file whose two labels differ would get the header's category.
  Reading the map label needs a `sims-formats` accessor, so it is left for
  a change there.
- **Which files the scan reads.** The table is only as faithful as the
  surface scan. If the scan skipped a file that 1.91 loads (for instance,
  one the IFF reader rejects), the lot's keys would already be off, and a
  complete table would read that pattern's key as category 2. A new error
  in the reader is where to look first if a download's floor sounds soft
  when it should not.

## Each motion's frame count (0x588efb, 0x597832, 0x596b60)

A sidestep's root displacement (0x588efb) works like this:

1. 0x597832 takes the clip's first motion whose bone is exactly `ROOT`
   (0x431726: equal length, then `memcmp`).
2. 0x588efb asks 0x596b60 for that motion's position at its own frame count
   (+0x14) less 1.
3. 0x596b60 returns the clip's position array at the motion's first index
   (+0x24) plus that, and checks nothing.

`sims_content::Clip::frames` is only the first motion's count, so the VM
used to trap with `0x596b60` whenever `ROOT` was not the first motion.

`sims_content::Channel` now keeps each motion's own `frames`. The VM reads
position `first + frames - 1` for whichever motion is `ROOT`. A motion of
zero frames reads the position before its first.

Two clips compare equal when their motions match in everything but their
frame counts, and the first `ROOT` motion's count (`Clip::root`) is the
same. The library refuses a clip with two definitions it cannot order, and
only when the definitions differ. A count that nothing reads should not
count as a difference there.

Two cases still trap with `0x596b60`. In both, the original reads memory
the port does not model:

- An index off the clip's positions.
- A `ROOT` motion with no positions. Its first index is in the file, but
  `sims_formats::animation` drops it when the motion's position flag is 0.
  Keeping it would be a `sims-formats` change.

None of the Complete Collection's 7,857 clips with a `ROOT` motion reaches
either case. Each has `ROOT` first, has positions, and has the same frame
count as the clip, so play there is unchanged. The change matters for
downloaded animations.

## Not changed

- `Saved::FORMAT` stays 18. Neither table nor `Channel` is saved: a load
  rebuilds them from the install.
- `PROTOCOL_VERSION` and `ALBUM_FORMAT` are unchanged, and so is the
  rendering ratchet.
