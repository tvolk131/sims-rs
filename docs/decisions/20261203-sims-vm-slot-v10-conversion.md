# sims-vm loads SLOT entries older than version 10 as 1.91 converts them

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/program/loading.rs` (new `read_slots` and
    `as_loaded`; the library's SLOT load)
  - doc comments in `program/lookup.rs` (`Program::slots`),
    `routing/slot.rs` (`route_slot`) and `selection.rs` (the head-slot flag)
  - test: `program/tests.rs`
- **Closes:** the residuals "The SLOT reader's conversions for older
  versions, in `sims-vm`", "The defaults before version 5" and "A stale
  `sims-vm` comment" of `20261202-formats-slot-v5-and-ui-hud-language.md`
  (#721), and "The conversions themselves" of
  `20261202-sims-render-word20-slot-and-doc-sync.md` (#728)

Everything here was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`), from the disassembly only.
This ADR claims no new live-capture coverage. Every strict pin is
unchanged (see Verification).

## Context

1.91 builds an object's slot table from its definition's SLOT chunk
(`0x46e2d1`). For each entry it runs the entry constructor (`0x46e068`) and
then the entry reader (`0x46e0de`). The reader reads the fields the chunk's
version stores (#721's table), and then, for older versions, changes some
of them in place. `sims_formats::execution::Slots::parse` keeps the stored
units by design, and fills the fields a version does not store with the
port's own defaults. `sims-vm` dropped the version when it loaded the
table, so every reader of `Program::slots` saw the stored units:
`route_slot` copied a stored proximity of 2 into the distance search, where
1.91 uses 32.

## The constructor's defaults (`0x46e068` → `0x46dd48`)

The constructor fills a default record (`0x46dd48`) and copies it into the
entry (`0x46e08c..0x46e0cb`). It then zeroes the maximum size, the word
after it and the height (`0x46e0ce..0x46e0d6`).

| Field | Entry offset | 1.91 default | `sims_formats` default |
|---|---|---|---|
| proximities | `+0x30..+0x38` | 16 each (`push 0x10` at `0x46dd4a`, stored at `0x46dd7f..0x46dd85`) | `[0; 3]` |
| maximum size | `+0x10` | 0 (`0x46e0d0`) | 100 |
| the word after it | `+0x14` | 0 (`0x46e0d3`) | 0 |
| gradient | `+0x3c` | 0.1875 (`0x3e400000`, `0x46dd5c`) | 0.0 |
| height | `+0x18` | 0 (`0x46e0d6`) | 0 |
| facing | `+0x40` | -2 (`0x46dd78`) | -2 |
| resolution | `+0x44` | 16 (`0x46dd88`) | 16 |

So, before version 5, the proximities and the maximum size differ, and
before version 7 the gradient does.

## The reader's conversions (`0x46e0de`)

- **Below version 9** (`0x46e240` jumps to `0x46e254` when the version is
  below 9): if flag bit `0x200` is set, the facing becomes -3 and only
  `0x200` is cleared (`0x46e25c`, `0x46e263`). Otherwise, if bit `0x400` is
  set, the facing becomes -1 and only `0x400` is cleared (`0x46e26d`,
  `0x46e271`). With neither bit, the facing keeps the constructor's -2. So
  flags `0x600` give -3 and keep `0x400`. The flags are written back at
  `0x46e274`.
- **Below version 10** (`0x46e277` jumps to `0x46e28b` when the version is
  below 10): each of the three proximities is shifted left by 4
  (`shl eax, 4` at `0x46e297`, `0x46e2a0` and `0x46e2ac`, so the bits
  shifted out are lost), and the gradient is multiplied by `[0x667278]`,
  which is 0.0625 (`0x46e28e..0x46e2a3`). The resolution keeps the
  constructor's 16.

A power-of-two scale of an `f32` is exact apart from subnormal results,
and the x87 path rounds once to `f32` on the store, so `gradient * 0.0625`
in `f32` gives the same bits.

## Decision

`program/loading.rs` now loads a SLOT through `read_slots`. It parses the
chunk with `Slots::parse` and passes each entry through
`as_loaded(version, entry)`, which applies, in this order:

1. Before version 5, the proximities are 16 and the maximum size is 0.
2. Before version 7, the gradient is 0.1875.
3. Before version 9, the facing is taken from the flags, clearing only the
   bit it took.
4. Before version 10, the proximities are shifted left by 4 (wrapping) and
   the gradient is multiplied by 0.0625.

A version-10 entry is unchanged. The other fields (kind, offset, standing,
sitting, ground, snap target, height, and the word after the maximum size
from version 5) are as stored at every version.

The conversion happens once, where the library stores the table
(`LibraryData::slots`), so every reader gets 1.91's values. That includes
`Program::global_routing_slot`: the lot's table of the global file's
SLOT 100 goes through the same reader: `0x440635` and `0x4430e9` call
`0x46e2d1`, which parses each entry with the reader (its call is at
`0x46e66f`, the only call to `0x46e0de`). The readers are
`Program::slots`, `Program::routing_slot`, `Program::global_routing_slot`
and, through them:

- `route_slot`, used by Go To Slot and Snap (proximities, gradient, facing,
  resolution, flags);
- the head-slot flag in `selection.rs` (the word after the maximum size);
- the readers in `head.rs`, `reach.rs`, `headline.rs`,
  `placement/find.rs` and `placement/stars.rs`.

Those last readers read only fields that are never converted (kind,
offset, height).

`sims-formats` keeps the stored units and its own defaults. Converting
there would change what `sims-antics` lifts and encodes, and `sims-render`
reads no converted field (#728's audit). This PR does not touch it.

The stale comment in `selection.rs`, which said a version-5 SLOT's word
reads as 0, now says that a SLOT older than version 5 has no such word and
gets the constructor's 0. `Program::slots` and `route_slot` now say that
their entries are converted.

### Installed SLOTs this touches

A census of the Complete Collection install's SLOT chunks (from 1.91's
layout, counts only):

| Version | Chunks | Entries converted |
|---|---|---|
| 4 | 51 | 121 (51 container, 70 routing), with the constructor's defaults |
| 6 | 677 | 679 (182 container, 497 routing) |
| 7 | 71 | 159 routing, of which 24 take their facing from the flags |
| 8 | 15 | 29 (14 container, 4 of kind 1, 11 routing) |
| 9 | 1 | 1 routing |
| 10 | 899 | none |

## Pin impact

The gate checked the pins before any test was written. With the conversion
in, the full `sims-vm` suite was run with `SIMS_INSTALL`, `SIMS_UD2_AFTER`
and all five Scenario captures (1, 2, 3, 3B and 4) set. Every test passed
with its pins as they were: the full-day and night captures, the import,
and the Scenarios. No pin was moved, and `ratchet.txt` is untouched.

This shows only that the recorded assertions those tests check still hold.
It does not show which SLOT entries the replays used, nor that a route
through a converted entry matches 1.91. Live coverage of converted entries
is unverified.

## Test (install-free, synthetic)

`slot_entries_older_than_version_10_load_as_1_91_converts_them` builds
one-entry SLOT chunks of versions 4, 6, 8, 9 and 10 in 1.91's layout and
reads them through `read_slots`:

- **Version 4:** the constructor's proximities, shifted to 256; maximum
  size 0; the default gradient scaled to 0.01171875. Flags `0x601` give
  facing -3 and keep `0x401`.
- **Version 6:** the stored proximities shifted. The third is
  `0x1800_0001`, which becomes `i32::MIN + 16`: bit 28 is shifted out and
  lost. The default gradient is scaled.
- **Version 8:** the stored gradient scaled (0.5 → 0.03125) and the height
  read. Flags `0x401` give -1 and leave 1. Flags 1 leave the facing at -2.
- **Version 9:** the facing is read (2) and the flags are kept (`0x601`),
  with the proximities and gradient still converted.
- **Version 10:** everything as stored, resolution 8 included.

At every version, the kind, offset, standing, sitting, ground and snap
target are as stored.

## Residuals

- **Versions 3 and below.** `Slots::parse` refuses them, as before. No
  installed SLOT is below version 4. This belongs to `sims-formats`
  (#728's residual).
- **Non-finite geometry.** `Slots::parse` still refuses a chunk with a
  non-finite gradient or offset, which 1.91 reads. This belongs to
  `sims-formats` (#728's residual).
- **Snapshots written before this change.** Two pieces of saved state can
  still hold values made from stored, unconverted entries. A restore
  copies both as they are.
  - The lot's `slot_flags`: Go To Routing Slot keeps a slot's flags there
    while they differ from the type entry's. A word saved from a stored
    entry, such as `0x4201` from a version-7 entry with flags `0x201`, still
    carries the `0x200` the loader now clears. Go To Routing Slot and Snap
    take that word whole, so the stale bit comes back for that slot.
  - A route in progress keeps its own copy of the slot record in its
    context, and a resumed route can search again with that copy.

  The conversion applies whenever a slot record is taken fresh from the
  library. Only snapshots written before this change are affected, the same
  stance #723 took for saved `bound` flags. Masking the stale bits on read
  was tried and dropped. Existing Snap tests use `slot_flags` overrides that
  change other bits, so the saved word is a full flags override, not just
  the near flag. `Saved::FORMAT` stays 18.
- **Live coverage.** Unverified: no live capture is known to check a route
  through a converted entry (see Pin impact).
- **The field doc in `sims-formats`.** `Slot::proximity` says proximities
  stay in the stored units. That is true of `Slots::parse`, but the entries
  `sims-vm` hands out are converted. Qualifying that doc belongs to
  `sims-formats`, outside this PR's scope.

## Verification

- `cargo test --release -p sims-vm --no-fail-fast`, run twice: once with
  `SIMS_*` unset, and once with `SIMS_INSTALL`, `SIMS_UD2_AFTER` and the
  five Scenario captures set. All pass, the pins are bit-exact, and nothing
  is left in `$TMPDIR`.
- `cargo fmt --all -- --check` and `cargo clippy --release --workspace
  --all-targets -- -D warnings`.
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p sims-vm`, public and
  `--document-private-items`: 0 warnings.
- `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
- `scripts/check_repository.py --history HEAD`: 0 violations.
