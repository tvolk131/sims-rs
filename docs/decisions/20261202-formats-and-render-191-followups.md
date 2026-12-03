# sims-formats and sims-render: 1.91 follow-ups for the type table, bone names and the string loader

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-formats/src/lot.rs` (`ObjectTypes::parse`)
  - `crates/sims-formats/src/saved_objects.rs` (`Objects::parse` looks up a
    record's saved type)
  - `crates/sims-formats/src/avatar.rs` (`read_skeleton`)
  - `crates/sims-render/src/neighborhood/iff.rs`
    (`load_native_string_table`, `native_us_entries`) and its two callers in
    `neighborhood/lot_data.rs`
  - tests: the unit tests in `lot.rs` and `saved_objects.rs`,
    `tests/integration/avatar_codecs/avatar.rs`, and
    `neighborhood/tests/layout.rs` in sims-render

This wave closes three residuals that earlier passes left in these two
crates:

- the type table parser, from the sims-vm core pass
  (`20261202-sims-vm-core-191-parity.md`, residual "The type table's
  parser");
- R5, bone names that differ only in case, from
  `20261202-content-and-people-191-registry-and-zoning.md`;
- R3, the neighborhood string reader, from the same decision.

Each was checked against the 1.91 image (`sims-image-00400000.bin`, base
`0x400000`). The check is against the disassembly only. This ADR claims no
new live-capture coverage.

No public signature changed. Four pieces of behaviour changed:

- `ObjectTypes` stops at a zero GUID and reads tables it used to refuse.
  It now refuses one kind of table it used to read: one where a GUID repeats
  with another type ID.
- `read_skeleton` accepts bone names that differ only in case.
- The render string reader no longer falls back to `CST` when a `STR#`
  fails to parse.
- The render string reader replaces 0xa1 and 0xd5 in length-prefixed rows.

Shipped files do reach the zero-GUID branch: every shipped type table
ends with one. They read the same entries as before. No shipped file
reaches any other changed path. `Saved::FORMAT` stays 18 and
`PROTOCOL_VERSION` stays 12. The Goth and Scenario hashes and the ratchet
are unchanged.

## 1. Type table (`objt`): Fixed, with kept boundaries

The chunk reader `0x464ec1` passes two things to the table reader
`0x43a516` (through vtable `0x66702c` → `0x43f1c2`): the header's version
and the data after the 12-byte header. The version is the raw
little-endian word at +4. Nothing checks the tag. The first byte of the
payload sets the byte order of every number the stream reads after it
(`0x464970`, `0x464885`).

In read mode, `0x43a516` works like this:

1. It reads a GUID (`0x43a679`). A zero GUID ends the table
   (`0x43a67e`). After each entry it reads the next GUID and loops while
   that GUID is not zero (`0x43a7f2`, `0x43a7f7`).
2. When the version, compared signed, is above 0 (`0x43a68f`), it reads
   the two signatures.
3. It reads the type ID, a 16-bit word.
4. When the version is above 1, it reads the kind (`0x43a6ba`).
   Otherwise the kind is -1 (`0x43a6cd`).
5. It reads the name (`0x464b96`): NUL-terminated, then padded to an even
   offset.
6. When the version is 3 or more, it reads one more word (`0x43a6dd`).
   Otherwise that word is 0 (`0x43a6f1`).
7. It translates the GUID (`0x43a6fb`) and finds the definition
   (`0x43ac10`). It writes the ID (`0x43a784`) and sets the changed flag.
   With signatures, the flag comes from comparing them (`0x43a78d`). With
   none, it comes from the definition alone: `0x4575d2` tests whether
   word +0x12 is 2.

Nothing checks for a repeated type ID. The memory stream reads with no
bound, so a table with no zero GUID reads past its buffer.

`ObjectTypes::parse` now matches this, except for four kept boundaries:

| Case | Before | Now |
|------|--------|-----|
| Zero GUID | Skipped; the parser read on | Ends the table; trailing bytes are not read |
| End of data between entries, no zero GUID | Ends the table | Unchanged. The clean-room house writer emits such tables; the original reads past its buffer here |
| Entry repeating an earlier one's GUID and type ID | Refused | Kept, in file order |
| Entry repeating an ID with another GUID | Refused | **Kept refused** |
| Entry repeating a GUID with another ID | Read (only IDs were checked) | **Refused** |
| Version 1 | Refused | Read: signatures, no kind (`u16::MAX`, the original's -1), no extra word |
| Version 2, 3 | Read | Unchanged |
| Version 4 and up (signed positive) | Refused | Read as version 3 |
| Version 0 and below (signed) | Refused | **Kept refused** |
| Nonzero first byte (byte-swapped) | Version 2 or 3 read little-endian; others refused by the version check | **Kept refused**, now explicitly |
| Tag other than `tjbo` | Refused | **Kept refused** |

Why these four stay refused:

- **Conflicting repeats.** In the original, each entry overwrites its
  definition's ID (`0x43a784`), so a GUID's last entry decides its ID.
  When two definitions end on one ID, the ID table, rebuilt in catalog
  order (`0x43de14..0x43de89`), decides which one the ID names.
  `Interpreter::read_types` (sims-vm) does the same. But
  `World::from_house` (sims-sim, used by `sims_render::open_house`) maps
  IDs in file order, and it lies outside this change's files. Accepting
  only the repeats that change nothing keeps the readers in step for the
  GUIDs as stored. Two limits remain. The house's GUID table, applied
  by the callers after parsing, can make two stored GUIDs one (F7). And
  a repeat of both GUID and ID may still give another kind; the
  parser keeps it, and `Objects::parse` refuses a record that names
  that ID.

- **Version 0 and below.** These tables have no signatures. The original
  then flags a type changed by its definition (`0x4575d2`). The loader's
  change test (`Interpreter::type_changed` in sims-vm) compares the saved
  signatures. `ObjectType` has no field to say a table has none, and
  adding one would break every struct literal downstream.
- **Byte-swapped tables.** Every number here is read little-endian. The
  original does not swap the version (`0x464ec1` reads +4 raw), so a
  big-endian header's version was already refused here. A table with a
  nonzero first byte and a raw version of 2 or 3 was read little-endian,
  where the original swaps its numbers. Now it is refused.
- **The tag.** The parser keeps its existing check.

### The object reader and the new tables

`Objects::parse` used to take the first type entry with the record's ID.
It reads part of a record by that entry's kind. It now resolves the ID
through `SavedTypes`:

- A table before version 2 has no kinds. A record that names a type in
  such a table is refused. The original reads the kind from the
  definition, which sims-formats does not have.
- Each GUID's last entry decides its ID (`0x43a784`), and an ID names the
  GUID whose last entry gives it. The original looks the ID up the same
  way (`0x43bf27..0x43bf5f`).
- An ID can still be ambiguous without the catalog: two GUIDs may end on
  it, or one GUID's entries may disagree on its kind. A record that names
  such an ID is refused. The parser already refuses such tables; this
  guard also covers tables built by hand.

The other callers only translate GUIDs or list entries.

### Census

The Complete Collection holds 849 `objt` chunks: 798 in house files and
51 in family files. Every one has byte order 0 and the tag. The house
chunks are version 2 (348) or 3 (450); the family ones are all version 2.
Each ends with exactly one zero GUID, at the end of the chunk, and none
repeats a GUID or a type ID. So every shipped table reads the same entries
as before.

### Tests

The unit tests in `lot.rs` (`object_type_tests`) cover:

- the zero GUID ending the table, with unreadable bytes after it, and a
  zero GUID first;
- the end of data between entries, against every truncation inside an
  entry;
- an entry repeating both GUID and ID kept, and the three conflicting
  repeats refused;
- each version's layout: 1, 2, 3, 4 and `i32::MAX`;
- the version, byte-order and tag refusals, including versions 0,
  `u32::MAX` and `0x80000000`.

In `saved_objects.rs`:

- `a_type_id_names_the_definition_whose_last_entry_gives_it`, which
  covers:
  - a GUID that moves to another ID, leaving the old ID to another GUID
    or to no GUID;
  - two GUIDs ending on one ID;
  - one GUID with two kinds;
- `a_type_table_without_kinds_reads_no_records`.

## 2. Bone names compare with case: Fixed

`0x599028` adds a bone to a skeleton. It files the bone under its name's
number (`0x599042` → `0x59875c`), in slot table +0x70 (`0x599071`).
`0x59875c` looks the name up in a hash table at `0x6f6d80`
(`0x59b536`), and a new name takes the next number. The key comparison
`0x59b536` → `0x431726` compares length, then bytes (`memcmp`
`0x6363e0`). So:

- Names that differ only in case are two bones with two numbers.
- An exact repeat gets the same number, and the later bone takes the slot
  (`0x599071`). A lookup by name (`0x5990e0`) then finds the later bone.

`read_skeleton` now checks names exactly, case included. An exact repeat
is still refused. Lookups here (`rig::bone` in sims-people,
`Skeleton::bone` in sims-content) find the first bone with a name, where
1.91 finds the last. Refusing the repeat keeps every accepted skeleton
exact.

Census: 5 BCF skeleton catalogs ship, each with one skeleton. In each one,
no bone name repeats in any case, the first bone's parent is `NULL`, and
every parent comes before its child.

Test: `bone_names_compare_exactly_with_case` (sims-formats
`tests/integration/avatar_codecs/avatar.rs`). It checks that:

- `arm` and `ARM` are two bones, and a child of `ARM` links to `ARM`;
- a parent named in another case is unknown;
- an exact repeat is refused.

## 3. Neighborhood string reader: Fixed

`0x4702f9` calls the loader `0x46feac` for `STR#` (`0x47031a`). Only when
that call fails does it call it again for `CST` (`0x47033b`).
`0x46feac` fails (returns -1, `0x47021a`) only when there is no file, or
when the resource lookup (`[vtable+0x38]`, `0x46ff01`) returns nothing
(`0x46ff10`). Once it has the resource it reads whatever bytes are there,
and returns 0. In a count-led table of length-prefixed rows (`0x4700d7`),
byte 0xa1 becomes `o` and 0xd5 becomes `'` (`0x4700f5..0x47010b`).

sims-render now matches this:

- `load_native_string_table` uses the `STR#` whenever `NativeIff::get`
  finds it. A `STR#` that `StringTable::parse_chunk` cannot read gives no
  table. It does not fall back to `CST`, whose rows the original never
  reads in that case. `CST` is read only when `get` finds or reads no
  `STR#`. That covers a `STR#` that is not listed, and one whose entry
  points outside the file, at a chunk of another tag or at an oversized
  one (`0x41d316..0x41d36e`).
- `native_us_entries` now returns each row's bytes (`Cow<[u8]>`). It
  applies the 0xa1/0xd5 fix-up to `Format::Pascal` and
  `Format::MacResource` rows. Version -3 ordering is unchanged, and other
  formats keep their bytes. The two callers (`LotLocations`, `LotZoning`)
  now read these bytes. Before, each picked raw-or-decoded bytes itself.

This matches sims-content's `zoning_strings` and `language_set_zero`
(#713).

Tests (`neighborhood/tests/layout.rs`):

- `length_prefixed_rows_have_0xa1_and_0xd5_replaced`: count-led and
  version-0 rows are fixed up, so a zoning row reads `community`.
  Version -1 keeps both bytes, so its row falls back to residential.
- `the_cst_table_is_read_only_when_str_is_absent` covers four cases:
  - `CST` alone is read;
  - a `STR#` that reads wins over a `CST`;
  - a `STR#` that does not read gives no table, even with a `CST` beside
    it;
  - with neither, there is no table.

The ratchet (`SIMS_RATCHET`) stays 28/28 byte-identical, and
`ratchet.txt` is untouched.

## Residuals

| # | Owner | What | 1.91 addresses |
|---|-------|------|----------------|
| F1 | sims-vm | The `Interpreter::read_types` doc comment (`load.rs`) still lists the parser's three old differences. Item 1 above replaces them. Four refusals remain: versions 0 and below, byte-swapped tables, the tag check, and repeats that change a GUID's ID or an ID's GUID. | `0x43a516` |
| F2 | sims-formats / sims-vm | A version-0 type table, whose changed test is `0x4575d2`: word +0x12 of the definition is 2. Supporting it needs a way to mark an entry as having no signatures, and a change to the sims-vm change test. | `0x43a68f`, `0x43a7c8`, `0x4575d2` |
| F3 | sims-formats | Byte-swapped type tables (first payload byte not zero) are refused. The original swaps every number after the header, but takes the version as the raw little-endian word at +4. With a raw version of 2 it reads the version-2 layout, with swapped numbers. A header written big-endian gives the byte-reversed word: version 2 reads as 0x02000000 (version-3 layout), 0x100 as 0x00010000 (version-3 layout), and 128 as 0x80000000, which is negative (version-0 layout). | `0x464ec1`, `0x464970`, `0x464885` |
| F4 | sims-formats / sims-sim | Four refusals stand where the original resolves through the catalog. `ObjectTypes::parse` refuses repeats that change a GUID's ID or an ID's GUID. `Objects::parse` refuses a record whose ID two GUIDs end on, or whose GUID has two kinds, and any record in a table before version 2. The ID table's catalog order and the definition's kind both need the catalog. Lifting the parser refusal also needs `World::from_house` (sims-sim) to resolve IDs as `Interpreter::read_types` does. | `0x43a784`, `0x43de14..0x43de89`, `0x43bf27..0x43bf5f`, `0x43a6cd` |
| F5 | sims-formats | 1.91 links a bone's parent when it adds the bone (`0x599086..0x5990d4`). The first bone added becomes the root whatever its parent's name. A later bone whose parent is not found starts another root (`0x5990a2..0x5990b1`). The lookup `0x5990e0` sees the bones already added, and also this bone: `0x599071` files it before `0x599099` looks up its parent. So a later bone that names itself as its parent links to itself. `read_skeleton` requires exactly one `NULL` parent and resolves parents anywhere in the skeleton. All 5 shipped skeletons give the same tree both ways. Not checked: that `0x599028` is called in file order. | `0x599028`, `0x599086..0x5990d4`, `0x5990e0` |
| F6 | sims-render | A listed `STR#` that `NativeIff::get` cannot read is treated as absent, so `CST` is tried. That covers an entry pointing outside the file, at a chunk of another tag, or at an oversized one. Whether each such failure also makes the original's lookup return nothing is not traced. | `0x46ff01`, `0x41d316..0x41d36e` |
| F7 | sims-content / sims-sim | Pre-existing, unchanged here. The parser's repeat check sees the GUIDs as stored. The callers then translate them through the house's `Gtab` (`sims-content` `neighborhood.rs`, `family_import.rs`), which can make two stored GUIDs one. Take `A → 7, B → 8` with `A` translated to `B`. 1.91 and `Interpreter::read_types` leave `B` at 8 only, but `World::from_house` maps both 7 and 8 to `B`. Other pre-existing gaps between those readers: a definition the save does not list can end up named by ID 0 in 1.91's rebuild, and a GUID with no definition passes `World::from_house` while VM loads refuse it. A check after translation belongs in sims-content. No shipped file has a post-translation conflict. | `0x43a6fb`, `0x43a784`, `0x43de14..0x43de89` |

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --release --workspace
  --all-targets -- -D warnings`.
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p sims-formats -p
  sims-render`, with and without `--document-private-items`: no
  warnings.
- `cargo test --release --no-fail-fast -p sims-formats -p sims-render -p
  sims-content -p sims-people -p sims-vm`, run twice:
  - with every `SIMS_*` variable unset;
  - with `SIMS_INSTALL`, `SIMS_UD2_AFTER` and the five scenario captures
    set.

  Every pinned hash is bit-exact.
- `SIMS_RATCHET`: `ratchet: ok`, 28/28.
- `python3 scripts/check_repository.py --history HEAD`: 0 violations.
