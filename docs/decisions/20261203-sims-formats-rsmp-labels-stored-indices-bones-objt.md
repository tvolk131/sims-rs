# sims-formats: resource-map labels, a motion's stored first indices, bones linked as added, byte-swapped type tables

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-formats/src/iff.rs` (`Iff::resource_label_bytes`; the
    map readers' label cursor)
  - `crates/sims-formats/src/animation.rs` (`StoredIndices`,
    `read_bcf_with_stored_indices`)
  - `crates/sims-formats/src/avatar.rs` (`read_skeleton`)
  - `crates/sims-formats/src/lot.rs` (`ObjectTypes::parse`, new
    `ObjectTypes::parse_chunk`)
  - `crates/sims-formats/src/execution.rs` (`Slot` docs only)
  - tests: `tests/integration/boundaries.rs`,
    `tests/integration/avatar_codecs/{animation,avatar}.rs`, and
    `lot::object_type_tests`
- **Follows:**
  - the Residuals of #762 (plug-in floor categories and motion frames):
    `0x41cbe8` reads the resource-map label, and a motion with no
    positions drops its first index;
  - F2 to F5 of `20261202-formats-and-render-191-followups.md` (#718);
  - the parser-defaults residual of
    `20261203-sims-formats-slot-legacy-versions.md` (#732) and #731's
    "stored units" residual.

Everything here was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`) from the disassembly only,
and the resource-map labels also against every floor file in the
installed Complete Collection. This ADR claims no new live-capture
coverage. No pinned hash moves. Every change is additive, relaxes a
refusal, or changes only how a resource map with a label over 63 bytes
is read (none is installed). Every other workspace crate compiles and
passes untouched.
`Saved::FORMAT` (18), `PROTOCOL_VERSION` (12), `ALBUM_FORMAT` (2) and
`ratchet.txt` are unchanged.

## 1. A resource's label comes from the resource map: Added

1.91 keeps one record per resource-map entry. `0x41b7cb` reads each
entry's offset (`+0xc`), ID (`+0`), flags, and its label (`+0x10`)
through `0x464c3e`. The label lookup `0x41cbe8` finds the resource
(`0x41bb5f`) and returns that entry's `+0x10` label, or an empty string
and error -0x62 when there is none. Only a file opened without a map
takes its labels from the chunk headers: the open copies each header
label in (`0x41c57f..0x41c5db`).

Either way the label lands in a 64-byte buffer (`0x41c14f`, `0x41c582`).
The copy `0x46f748` measures the source to its NUL, then keeps at most 63
bytes so the NUL fits. In the map `0x464c3e` then moves on by the bytes
it copied plus one (`0x464ccb`), not by the label's length, before
aligning to an even offset. So when a map label is longer than 63 bytes,
the next entry is read from inside it, 64 bytes after it starts.

`Iff::resource_label_bytes(chunk)` returns the label the map gives that
chunk when the map is in use, and the header label otherwise: no map, a
map the reader ignores or failed to read, or a chunk the map does not
list. Both are capped at 63 bytes. Repeated entries follow the resource
table: the dropped repeat's label is dropped with it. `Iff::label_bytes`
is unchanged and still gives the header's 64 bytes when no NUL ends them.

The map readers in `iff.rs` (`Iff::parse`'s, `Iff::scan_types`'s and
`Iff::scan_types_from_reader`'s, which streams maps over 64 KiB, and
`ResourceMap::parse`) now move on after a label as `0x464ccb` does.
Before, they moved on by the label's full length. A map with a label over
63 bytes then failed to read (its count of entries no longer matched its
bytes), or read entries 1.91 does not. Three details follow from this:

- **Each label is looked at for 63 bytes only.** A label with no NUL
  among them is cut there. 1.91 measures on to the NUL, and past the map
  when there is none, but keeps no more. Scanning to the NUL would read a
  long label once per entry read from inside it, which is quadratic. So
  a label with no NUL at all, which used to be refused, is now read as
  its first 63 bytes.
- **1.91 stops after the map's last entry.** When that entry's label is
  cut, the rest of it, its NUL and the pad to an even offset are left
  unread. Before, a 64-byte final label was read whole. Now it is cut,
  so those bytes would be left over, and the readers accept exactly them.
  Any other bytes after the last entry are still refused, as before.
- **The writer already refuses map labels over 63 bytes.**

The tests hide an entry inside a long label and check that every reader
finds it. The cases are: the hidden entry's label short, cut with its
final NUL and pad left over, and 70,000 bytes long (the streaming path).
Another test reads a map of about 1,100 entries, all inside one
80,000-byte label, in one pass.

Install check (`SIMS_INSTALL`): 209 floor files, 11 loose and 198 inside
FAR archives. Every one has a map that the open uses (none lists a map
with ID 0), and each of its 796 sprites has exactly the same label in
the map as in the header. So the one caller (#762's floor
categories) gives the same result either way, and the accessor is what
the port should call from now on.

## 2. A motion keeps its stored first indices: Added

The binary motion reader `0x596818` (called at `0x5970b9`) reads the
frame count (`+0x14`), duration (`+0x18`), translation flag (`+0x1c`),
rotation flag (`+0x20`) and the two first indices straight into the
motion: the first translation index at `+0x24` (`0x5968d4`) and the first
rotation index at `+0x28` (`0x5968e7`). Nothing clears an index whose
flag is 0. The text reader `0x596467` (from `0x596d7c`) stores the same
six fields unconditionally (`0x596565..0x596585`). The constructor
`0x594f48` zeroes them first. The sampler `0x596b60` reads the stored
index whatever the flag. `Motion::translation` and `Motion::rotation`
are `None` when the flag is 0, so they cannot carry the index.

`Motion` is built as a struct literal outside the crate (sims-people), so
it gains no field. Instead:
- `StoredIndices { translation, rotation }` holds the two words as
  stored;
- `read_bcf_with_stored_indices` reads exactly as `read_bcf` does (same
  animations, same refusals) and pairs each animation with one
  `StoredIndices` per motion.

Tests cover:
- a flag of 0 with indices 7, 30, -1 and `i32::MIN`, all kept;
- a flag of 1 with an index out of range, refused by both readers as
  before;
- two motions with distinct indices on both channels, each flag set on
  one and clear on the other;
- equality with `read_bcf`, and every truncation.

## 3. Bones are linked as they are added (F5): Fixed

The loop at `0x598b6d` allocates, constructs, reads (`0x595947`) and
adds (`0x599028`) each bone in file order. The callers (`0x598918`,
`0x598ba8`, `0x598ed7`) ignore the add's result. In `0x599028`:
- the first bone added becomes the root, with no lookup (`[esi+0x60]` is
  0, `0x599086`);
- a later bone is filed under its own name (`0x599071`) and then its
  parent is looked up (`0x599099` → `0x5990e0`) among the bones added so
  far, itself included. Found, it becomes that bone's first child
  (`0x5990c5..0x5990d4`). Not found, it starts another root
  (`0x5990a2..0x5990b1`) and the add returns -1.

`read_skeleton` now does the same. The first bone is the root whatever
its parent name says. A later bone links to the earlier bone with its
parent's name (names compare with case, as #718 fixed), or else is a
root. So a parent named after a later bone, a missing parent, and a
later `NULL` all start another root. The exception is a `NULL` parent
when a bone is actually named `NULL`: the bone links to it. Parents now
always come before their children, so the cycle check is gone.

`0x599071` files a bone under its name by overwriting the slot, so in
1.91 a later bone with a repeated name hides the earlier one from later
lookups. The reader still refuses a name that repeats exactly (an
existing boundary), so at most one bone has any name and the lookup
cannot differ.

One refusal stays: a later bone that names itself as its parent. 1.91
links it to itself. `sims-people`'s `rig::resolve` would then recurse
without end, so the reader refuses the skeleton instead. No shipped
skeleton does this. All 5 shipped skeletons give the same tree as
before.

## 4. Byte-swapped type tables (F3): Fixed

`0x464ec1` takes the payload's first byte, sign-extended
(`movsx di, byte [esi]`), as the byte order. It passes the version as the
raw little-endian word at +4, never swapped (`0x464f19`, `0x464f21`).
The u32 reader `0x464970` and the u16 reader `0x464885` swap when that
order word is not 0 (`0x464a23`, `0x464936`).

`ObjectTypes::parse` now reads a table whose first byte is not 0 the same
way: GUIDs, signatures, IDs, kinds and the extra word big-endian, and the
version as the raw word. The layout follows that raw word. So a stream
whose header is big-endian, version 2, reads as `0x02000000` and takes
the version-3 layout, with its extra word. One whose version's low byte
is 128 or more reads as negative and is refused with the other versions
of 0 and below. The tag is still checked, as `tjbo`. The original does
not check it.

That is the stream as `0x464ec1` is handed it. The house loader
(`0x43de04` → `0x464e6d`) passes a callback, `0x464f49`. The resource
load (`0x41d3a7`) calls it when the resource's flags lack 0x10, then sets
the flag. The callback sets the first byte to 1 and byte-swaps the
version and the tag (`0x472fbf`). So a big-endian resource, written
whole big-endian with tag `objt` and version 2, reaches `0x464ec1` as
version 2 with tag `tjbo`, and is read with version 2's layout. The new
`ObjectTypes::parse_chunk(bytes, flags)` does this, given
`Iff::resource_flags` (the map entry's flags when the map is used), as
`StringTable::parse_chunk` already does for string tables. With the flag
set it is `parse`. All 849 installed type tables (798 in houses, 51 in
family files) have the flag set in their chunk headers.

## 5. SLOT proximities: units documented, defaults kept

`Slot::proximity` is the stored word (`0x46e1e0..0x46e1ff`, entry
`+0x30..+0x38`). Below version 10 each stored unit is 16 of the router's
units: 1.91 shifts each proximity left by 4 at load
(`0x46e297..0x46e2ac`, bits shifted out lost), and scales the gradient
by 0.0625 (`0x46e28e..0x46e2a3`). The docs on `proximity`, `max_size`
and `gradient` now say so, and name 1.91's constructor values next to the
port's defaults.

The parser's defaults for the fields a version predates (proximities 0,
maximum size 100, gradient 0.0) are kept. `sims-vm`'s `as_loaded` (#731)
overwrites them with 1.91's (16, 0 and 0.1875) and applies the
conversions, so a load gives 1.91's values either way. But
`sims-antics`' `v2_26_lint_cleanup_and_slots` test pins a maximum size of
100 below version 5. Changing the defaults would break a caller this
change must leave untouched.

## Kept boundaries

- **Version-0 type tables (F2).** Still refused. A version-0 entry
  stores no signatures, and its changed test (`0x4575d2`) compares
  definition word `+0x12` with 2 instead. Supporting it needs an
  `ObjectType` marker for "no signatures". `ObjectType` and `ObjectTypes`
  are built as struct literals in `sims-vm`'s tests, so it cannot gain a
  field here. It also needs `sims-vm`'s change test, which is out of
  scope.
- **Catalog-dependent refusals (F4).** Unchanged. A repeat that changes
  a GUID's ID or an ID's GUID, an `Objects` record whose ID two GUIDs end
  on or whose GUID has two kinds, and a record in a table before version
  2 all resolve in 1.91 through the catalog (`0x43a784`,
  `0x43de14..0x43de89`, `0x43bf27..0x43bf5f`, `0x43a6cd`). A parser has
  no catalog, and lifting these refusals means teaching `sims-vm`'s
  `read_types` and `sims-sim`'s `World::from_house` the same resolution.

## Residuals

| Owner | What |
|-------|------|
| sims-people | `rig.rs:120` says the skeleton reader "guarantees one root and no cycles". It now guarantees no cycles and parents before children, but may give several roots. `resolve` already places a bone with no parent at `root`, so behaviour is right and only the doc is stale. |
| sims-content | The floor-category reader (#762) reads header labels. It should call `Iff::resource_label_bytes`. Every installed file gives the same answer, so nothing changes in play. A root channel with no positions can now read its stored first index through `read_bcf_with_stored_indices`, where `0x596b60` needs it. The house and family readers (`neighborhood.rs`, `family_import.rs`) call `ObjectTypes::parse`. They should call `ObjectTypes::parse_chunk` with `Iff::resource_flags`, so that a big-endian table reads as 1.91 reads it. |
| sims-vm | `Interpreter::read_types`'s doc (`load.rs`) still lists the parser's old differences (F1). Byte-swapped tables are no longer refused. |
| sims-formats / sims-vm | F2 and F4 above. |

## Verification

- `cargo test --release -p sims-formats`, with `SIMS_*` unset and with
  `SIMS_INSTALL` set (the floor-label install test runs only then).
- `cargo clippy --release --workspace --all-targets -- -D warnings`,
  `cargo fmt --check`, and the three rustdoc `-D warnings` builds.
- `sims-people`, `sims-content`, `sims-vm`, `sims-antics` and `sims-sim`
  tests pass unchanged.
