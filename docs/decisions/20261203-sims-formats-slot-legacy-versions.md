# sims-formats: SLOT versions 0 to 3, and the reader's other boundaries

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-formats/src/execution.rs` (`Slot`, `Slots`,
    `Slots::parse`)
  - tests: new `tests/integration/slots.rs` in sims-formats
- **Follows:** the Residuals of
  `20261202-sims-render-word20-slot-and-doc-sync.md` (#728), "Versions 3
  and below" and "Non-finite geometry", and the SLOT findings of
  `20261202-formats-slot-v5-and-ui-hud-language.md` (#721)

Everything here was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`), from the disassembly only,
and against every SLOT chunk in the installed Complete Collection. This
ADR claims no new live-capture coverage. No pinned hash changes, and
`Slot`'s public fields are unchanged, so `sims-vm`, `sims-render` and
`sims-antics` compile untouched. This builds on #731
(`20261203-sims-vm-slot-v10-conversion.md`), which converts entries
below version 10 in `sims-vm`.

## 1. How 1.91 reads a SLOT chunk

The object constructor (`0x431aaf`) parses the definition's SLOT through
`0x46e2b9` → `0x46e2d1` when definition word 20 is not 0. The resource
stream (`0x464ec1`) skips a 12-byte header and passes the little-endian
word at byte 4 as the version (`push dword [esi+4]`, `0x464f21`). The
entry list (`0x46e5ec`) reads a count, sizes a vector of 0x48-byte entries
built by `0x46e068`, and reads each with `0x46e0de(stream, version)`.

The entry constructor `0x46e068` sets the kind and the offset itself,
copies `+0x1c..+0x44` from the template `0x46dd48` builds, then zeroes the
maximum size, the word after it and the height:

| Field | Entry offset | 1.91 default | Port default (unread) |
|---|---|---|---|
| kind | `+0` | 0xffff | — (always read) |
| offset | `+4..+0xc` | 0.0 | — (always read) |
| maximum size | `+0x10` | 0 (`0x46e0d0`) | 100 |
| the word after it | `+0x14` | 0 | 0 |
| height | `+0x18` | 0 (`0x46e0d6`) | 0 |
| standing, sitting, ground | `+0x1c..+0x24` | 0 | 0 |
| flags | `+0x28` | 0 | 0 |
| snap target | `+0x2c` | -1 (`0x46dd52`) | -1 |
| proximities | `+0x30..+0x38` | 16 (`0x46dd7f..0x46dd85`) | 0 |
| gradient | `+0x3c` | 0.1875, `0x3e400000` (`0x46dd5c`) | 0.0 |
| facing | `+0x40` | -2 | -2 |
| resolution | `+0x44` | 16 | 16 |

`0x46e0de` compares the version as signed (`0x46e0e1`) and has two
layouts:

| Version | Reads, in order | Entry size |
|---|---|---|
| 0 | x, y (floats), z as a word, sign-extended and loaded as a whole number (`0x46e121..0x46e142`), kind | 12 |
| 1 | x, y, z (floats), kind | 14 |
| 2 | as 1, then one word read and dropped (`0x46e154..0x46e15f`) | 16 |
| 3 (`0x46e180`) | kind, x, y, z, standing, sitting, ground, flags | 30 |
| 4 | as 3, then the snap target (`0x46e1c8`) | 34 |
| 5, 6 | as 4, then proximities ×3, maximum size, the word after it (`0x46e1da..0x46e217`) | 54 |
| 7 | as 6, then the gradient (`0x46e21c`) | 58 |
| 8 | as 7, then the height (`0x46e22e`) | 62 |
| 9 | as 8, then the facing (`0x46e240`) | 66 |
| 10 | as 9, then the resolution (`0x46e277`) | 70 |

For versions 0 to 2, read mode (`0x46e164..0x46e178`) sets standing,
sitting, ground and the flags to 0. They are already 0. Every other field
keeps the constructor's default, and the code then joins the version-3
path at `0x46e22e`.

After the reads, both layouts go through the same conversions:

- Below version 9, the facing comes from flag `0x200` (-3) or else
  `0x400` (-1), and only that flag is cleared (`0x46e254..0x46e274`).
- Below version 10, the proximities are shifted left by 4 and the
  gradient is scaled by 0.0625 (`[0x667278]`, `0x46e28b..0x46e2b0`). This
  applies to stored values and constructor defaults alike.

Other things 1.91's stream does or does not do:

- **Byte swap.** A non-zero first byte of the chunk sets the stream's
  swap word (`movsx`, `0x464edd`). After that, the 16- and 32-bit integer
  reads (`0x464885`, `0x464970`) are byte-swapped (`0x464936..0x46494f`,
  `0x464a23..0x464a46`): the count, the kind and every word field. The
  floats are not, because the binary float reader copies the four bytes
  as they are (read setup `0x464ae7..0x464aef`, copy loop
  `0x464af9..0x464b13`). Nor is the version, which is pushed raw
  (`0x464f21`).
- **Magic.** 1.91 never reads the magic at byte 8.
- **Bounds.** The binary read path (`0x464913..`) has no bounds check, so
  a short chunk is read past its end (`0x464917`).
- **Non-finite floats.** Nothing in `0x46e0de` checks for NaN or
  infinity. The offset is kept as read. The gradient goes through the
  pre-version-10 scaling (x87 arithmetic, `0x46e28e..0x46e2a3`), which
  keeps an infinity infinite and a NaN a NaN.
- **Later versions.** Each version test is "at least" and signed. So 11
  to `0x7fffffff` read with the version-10 layout, and `0x80000000` on
  read with the version-0 one.

## 2. The install scan

The new test `every_install_slot_parses_whole_with_a_zero_first_byte`
walks every loose `.iff` file under `SIMS_INSTALL` and every in-bounds
member of each `.far` archive whose header reads. It fails on any of
these with an IFF signature that does not parse, and it parses each SLOT
chunk. It skips an archive whose header does not read, and a member
outside its archive's payload, without failing. The Complete Collection holds 1,714 SLOT chunks
with 7,294 entries.

| Version | Chunks |
|---|---|
| 0 to 3 | 0 |
| 4 | 51 |
| 5 | 0 |
| 6 | 677 |
| 7 | 71 |
| 8 | 15 |
| 9 | 1 |
| 10 | 899 |
| past 10 | 0 |

Every chunk has:

- the `TOLS` magic;
- a first byte of 0, so 1.91 never byte-swaps an installed SLOT;
- exactly `16 + entries × size` bytes, with nothing after the last entry;
- finite geometry. Every chunk parses, and the parser refuses any chunk
  with a non-finite offset or gradient.

The test pins every fact in this list. It accepts any version the
parser reads at 4 or above (version 5 included), and it pins the
per-version counts above as lower bounds, as the interaction-table scan
does. The census itself is what shows that no version 0 to 3, 5 or past
10 ships.

## 3. Versions 0 to 3 are read (Fixed)

`Slots::parse` refused every version below 4. It now reads versions 0 to
3 with 1.91's layouts and sizes (12, 14, 16 and 30 bytes):

- Versions 0 to 2 fill `kind` and `offset`. A version-0 z is the
  sign-extended word as a float. The version-2 word is dropped. `standing`,
  `sitting`, `ground` and `flags` are 0, and `snap_target` is -1.
- Version 3 fills everything version 4 does except `snap_target`, which
  is -1 (the constructor's).
- Every field a version predates takes the same port default as before
  (the last column of the table in §1).

This only accepts input the parser used to refuse. Versions 4 to 10 read
exactly as before, defaults included. The brief kept the version-4
defaults, and `sims-vm`'s version-4 fixture parses through them.
`sims-antics`' encoder test covers every version from 4 to 10. The
encoder leaves the fields a version predates out of the bytes it writes,
so its output does not depend on the parser's defaults. It still refuses
a non-finite gradient at every version, 4 to 6 included. No installed
chunk is below version 4, so nothing loaded from the install changes. Read-only checks of the readers:

- **`sims-vm`** (`program/loading.rs`) now loads a version 0 to 3 SLOT
  instead of failing the object. Its `read_slots` runs `as_loaded` (#731)
  on every entry, and that function's tests are "below 5", "below 7",
  "below 9" and "below 10". So a version 0 to 3 entry gets 1.91's
  proximities 16, shifted to 256; maximum size 0; gradient 0.1875, scaled
  to 0.01171875; and, for version 3, the facing taken from the flags.
  Version 0 to 2 flags are 0, so the facing stays -2, as in 1.91. With the
  parser's kind, offset, words, snap target and height above, every field
  then matches what 1.91's reader leaves in memory.
- **`sims-render`** (`container_slots`) reads only kind, offset and height.
  Its pre-version-8 height of 0 matches 1.91 for these versions too.
- **`sims-antics`.** For a well-formed version 0 to 3 chunk, `lift_slot`
  still returns an error, but it now comes from its own "unsupported SLOT
  version" check after the parse succeeds. A malformed one (short, wrong
  magic, non-finite) fails in the parse first, as before. `encode_slot` writes only 4 to 10. `verify/safety.rs` now counts a
  version 0 to 3 SLOT's entries instead of reporting a parse failure.
- **Tests.** No test in any of these crates feeds a SLOT below version 4.
  The fixtures are versions 4 and 8.

Tests (install-free, synthetic, in `tests/integration/slots.rs`):

- `versions_0_to_2_read_the_offset_and_kind_only` checks:
  - two entries per version, read at the 12, 14 and 16-byte sizes;
  - the defaults;
  - `routing`;
  - every truncation is refused;
  - trailing bytes are ignored.
- `version_0_reads_z_as_a_signed_word`: `0xfffd` gives -3.0 and `0x7fff`
  gives 32767.0.
- `version_3_is_version_4_without_the_snap_target`: two 30-byte entries
  and every truncation. The same entries as version 4 differ only in the
  snap target, and the version-4 defaults are pinned.
- `the_header_boundaries` and `non_finite_geometry_is_refused_at_every_version`
  (§4).

The version 1 and 2 fixtures use fractional z values, so a float read as a
whole number would fail them. Version 0 uses whole-number z values,
because its z is a word.

## 4. Boundaries kept, now documented and tested

Each of these differs from 1.91, but no installed chunk reaches it (§2).
`Slots`' doc now lists them with their addresses.

- **Versions past 10 are refused.** 1.91 would read them with the
  version-10 or version-0 layout (§1). Nothing says what a later writer
  would add, so refusing stays safer than guessing. Tested for 11, 12,
  `0x7fffffff`, `0x80000000` and `u32::MAX`.
- **The magic must be `TOLS`.** 1.91 does not check it. Tested.
- **The first word is read and dropped.** Every field is little-endian,
  where 1.91 byte-swaps the count and the integer fields (not the floats
  or the version) after a non-zero first byte. The first word stays
  ignored, not refused: `sims-antics` keeps it as `SlotChunk::reserved`
  and writes it back, so refusing a non-zero value would turn a lifted
  chunk that encodes into one that no longer parses. Tested: a first byte
  of 1 parses as 0 does.
- **Short chunks are refused,** where 1.91 reads past the end. This is
  the same boundary the interaction table keeps. Tested at every cut.
- **Non-finite geometry is refused** (`non-finite SLOT geometry`), where
  1.91 checks nothing and carries NaN and infinity through (§1). No installed chunk has one, and
  the refusal keeps non-finite positions and gradients out of the
  routing and render maths. `sims-antics`' encoder refuses the same.
  Tested for NaN, +∞ and -∞ in x, y, z (not version 0's whole-number z)
  and, from version 7, the gradient, at every version 0 to 10.

## Residuals

- **The parser's own defaults.** `Slots::parse` still gives proximities
  0, maximum size 100 and gradient 0.0 for the fields a version predates,
  and applies no conversion; fields stay as stored, as #721 decided.
  1.91's values are `sims-vm`'s job: #731's `as_loaded` replaces these
  defaults and applies the pre-version-9 and pre-version-10 conversions at
  load, for versions 0 to 3 as for 4 to 9 (§3). Any other reader of
  `Slots` that needs 1.91's values has to do the same. `sims-render`
  reads only kind, offset and height, which need nothing.
- **`sims-antics` lift/encode below version 4.** `lift_slot` and
  `encode_slot` stop at version 4. A version 0 to 3 chunk therefore parses
  but does not lift. No installed chunk is affected. Out of this scope:
  `sims-antics` is read-only here.

## Verification

- `cargo fmt --all -- --check` and `cargo clippy --release --workspace
  --all-targets -- -D warnings` are clean.
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p sims-formats` gives
  no warnings, with and without `--document-private-items`.
- `cargo test --release -p sims-formats -p sims-antics -p sims-render -p
  sims-vm` passes with `SIMS_INSTALL` unset, with no `$TMPDIR` leaks.
- With `SIMS_INSTALL` set, the install scan passes with the counts in §2.
- `Saved::FORMAT` is 18, `PROTOCOL_VERSION` is 12, and
  `scripts/check_repository.py --history HEAD` reports no violations.
