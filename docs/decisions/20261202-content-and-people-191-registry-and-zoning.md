# sims-content and sims-people: 1.91 suit registry, bone binding and lot zoning

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-content/src/neighborhood.rs` (the zoning rows come from
    1.91's string loader)
  - `crates/sims-content/src/people.rs` (new `Skeleton::bone`)
  - `crates/sims-content/src/animations.rs` (new `Clip::binds`)
  - `crates/sims-people/src/rig.rs` (`bone` compares names exactly)
  - `crates/sims-people/src/attach.rs` (uses `rig::bone`)
  - tests: `crates/sims-content/tests/integration/{common,neighborhood}.rs`,
    the unit tests in `animations.rs` and `rig.rs`

This wave closes three handoffs to these crates. Items 3 and 4 of the
sims-vm primitives sweep (`20261202-sims-vm-primitives-191-parity.md`)
handed over the suit registry and the clip bone binding. The final
formats/content parity pass (`20261202-formats-and-content-191-final-parity.md`)
handed over the lot zoning loader. Each was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`).

The changes are additive. No public function lost or changed a signature.
`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. Nothing that the
shipped files exercise changes: the Goth and Scenario hashes and the
ratchet are unchanged.

## 1. Suit registry and lazy decode: Verified

The suit registry is a hash table at registry +0x28. Each entry holds:

| Offset | Field |
|--------|-------|
| +0 | name length |
| +4 | name |
| +0x10 | directory |
| +0x1c | file |
| +0x28 | lazy argument |
| +0x2c | loaded byte |
| +0x30 | appearance |

The lookup works like this:

- `0x5a223a` builds the key.
- `0x5a25dc` hashes it (`0x40febe` → `0x5b8ef9`, modulo the bucket count).
- `0x5a27f2` compares names: same length, then the same bytes, so case
  counts.
- `0x5a044d` finds the entry. If it is not loaded, it decodes it lazily
  (`0x5a38da`). It returns +0x30, or null on a miss. A hit clears the
  appearance's +0x34.
- `0x5a38da` joins directory and file (`0x412a3e`) and opens the result
  through the file table (`0x5b8f64` → `0x5b94ae`). If the file opens,
  `0x59e60e` decodes it. Either way `0x5a3965` sets the loaded byte, so a
  file that does not open or does not decode stays a miss.
- `0x59e60e` sends a `.cmx` name to the text reader `0x59e746` and anything
  else to the binary reader `0x59f087`.

The binary reader handles each skeleton or appearance it decodes by what
the registry already holds under that name:

- **Found and loaded:** the new one is discarded (`0x598d8a` for a
  skeleton, `0x5954a5` for an appearance).
- **Found, not loaded:** the new one fills the entry (`0x5a2207`, or
  `0x5a23a8`, which sets +0x2c).
- **Absent:** it is inserted as loaded (`0x5a1e37`, or `0x5a22a1` →
  `0x5a1fb1`).

A decode error stops the file, and the entries registered before it stay.

The `.ndx` reader `0x59fc48` reads a name and a catalog (`0x5b9201`, at most
0x400 bytes). It appends `.bcf` (`0x635970`, string `0x6d1d8c`), so a lazy
catalog is always a `.bcf`. It inserts only names that are absent
(`0x59fe53` → `0x5a2326` → `0x5a1fb1`, not loaded). Full-table walks
(`0x59fb82`, `0x587129`) also go through `0x5a38da`.

The port splits this state in two. `People::suits` is the filtered set:
the names a lookup can find, after the lazy decodes have run.

- An eager file's first entry for a name wins.
- An indexed name is added only if no eager entry has it, and only if its
  catalog really holds it.
- The first `.ndx` row for a name wins.
- A missing catalog is a miss.

The live registry is `People::indexed_suits` plus the loaded state that
sims-vm keeps (`crates/sims-vm/src/people.rs`). 1.91 can hold an unloaded
`.ndx` entry whose catalog lacks the name. That entry turns into a miss on
its first lookup. A lazy decode can also register a sibling that has no
`.ndx` row (`0x59f320`). The runtime state models both, so lookups agree.

The one place the port is more cautious is a catalog that exists but does
not decode. sims-vm reports it as `ResolvedSuit::Unknown` and fails loudly
instead of dressing the person unnamed. No shipped catalog fails to
decode, so this changes nothing in play. No code changed for this item.

## 2. Clip bone binding: Fixed in sims-people, helpers added

1.91 numbers every bone name once for the whole run.

- The numbers live in the global map at `0x6f6d80` (`0x59875c`). The next
  free number is at `0x6d1be8`.
- The map's key compare `0x431726` checks the length, then `memcmp`, so it
  is case-sensitive.
- A skin files each bone under its number (`0x599028`). It grows the vector
  at +0x70 to that number + 1 and leaves the gaps null.
- A motion keeps its bone's number at +0xc (set at `0x5964fa` for text and
  `0x59687a` for binary). Mesh bindings (`0x59485c`, `0x594ad8`), mesh bone
  lists (`0x599e50`) and find-by-name (`0x5990e0`) use the same map.

The layer at `0x597b41..0x597bb4` binds a motion when its number is below
the length of +0x70 and that slot is not null. That happens exactly when
the skeleton has a bone whose name is byte-for-byte equal to the motion's.

Changes:

- **`sims_people::rig::bone`** was case-insensitive. It now compares
  exactly. `attach.rs` had its own exact copy, which now calls `rig::bone`.
- **`sims_content::Skeleton::bone(name)`** is new: the exact lookup, for any
  caller.
- **`sims_content::Clip::binds(&Skeleton)`** is new: true when any motion
  names a bone of the skeleton.

A probe over the full shipped install found:

- 5 skeletons, with 29, 29, 37, 38 and 40 bones (40 distinct names).
- 70 motion bone names, 30 of which no skeleton has.
- 25 mesh-binding names and 40 mesh bone-list names.
- No name that differs from another only in case, and no skeleton with two
  bones that differ only in case.
- 8,024 clips. Every one binds at least one motion on every skeleton, and
  none has zero motions.

So the case fix and sims-vm's `bound: clip.motions > 0` (in
`primitives/animate.rs`) both agree with 1.91 on the shipped files. They
would differ only for a downloaded clip whose motions all name bones the
skeleton lacks.

Tests:

- `animations::tests::a_clip_binds_where_a_motion_names_a_bone_exactly`
- the case assertion in `rig::tests::the_rest_pose_chains_parents`

## 3. Lot zoning: Fixed

The zoning reader `0x424eec` → `0x424f35` loads string table 1 with
`0x4702f9(file, 1)`. That loader asks for `STR#` 1 first, with language
set 0. It retries with type `\0CST` when `0x46feac` fails (`0x470326`),
which happens only when the resource cannot be loaded. A missing chunk is
one way to fail. A chunk the resource layer rejects (`0x41d33b`) is
another. Once the loader has the resource, parsing returns success
(`0x470216`), even for a table with no rows. So an empty `STR#` 1 is an
empty table and does not fall back to `CST`. With neither chunk there is
no table (`0x424f25`).

The port retries only on a missing chunk. A `STR#` 1 whose payload does
not parse is reported as an error, not read as `CST`. No shipped file
does either.

The parser `0x46feac` handles the table like this:

- **Byte order:** without flag 0x10 it swaps the leading word (`0x470351`).
  This is `StringTable::parse_chunk`.
- **Version -1:** C strings, in file order.
- **Version -2:** string and comment pairs, in file order.
- **Version -3:** a language byte *b* maps to *b* - 1, and 0 maps to the
  table's own language, so codes 0 and 1 are both set 0. The place goes
  back to 0 whenever the mapped language changes. Each row of set 0 is
  inserted at the place, which pushes the rows after it back (`0x470482`).
  The other rows are skipped. The second pass at `0x47007c` takes only raw
  code 1, so it adds nothing.
- **Any other leading word:** it is the count of length-prefixed strings.
  0xa1 is read as `o` and 0xd5 as `'` (`0x4700f5..0x47010b`).
- **`CST`** (`0x470178`): the rows are the text between each pair of `^`.

`Neighborhood::zoning` used to read the table with `StringTable::parse`.
That parse takes the leading word as little-endian whatever the flags,
reads a leading 0 as a version with a count after it, and keeps the rows
in file order. It also never looked at `CST`. The new code follows the
1.91 loader: `parse_chunk` with the chunk's flags, the language-run
insert order, the 0xa1/0xd5 fix-up and the `CST` fallback. Rows are still
cut at 99 bytes and at the first NUL (`0x424fb9`).

Every shipped `LotZoning.iff` (the eight user neighborhoods and the four
templates) has the same shape: one little-endian `STR#` 1 (flags 0x10),
version -3, 20 contiguous language runs, a single run for code 1, no `CST`
and no 0xa1 or 0xd5 bytes. A before/after probe read all twelve folders
with no packs, with pack bit 0x80 and with all packs. The output was
byte-identical to `origin/main`.

Tests (`tests/integration/neighborhood.rs`):

- `zoning_comes_from_the_neighborhoods_table` now builds flag-0x10 tables,
  as shipped. Its length-prefixed case uses a count word.
- `zoning_rows_follow_the_string_loaders_order` covers:
  - two separate language-1 runs, where the later run wins, and the
    resulting table order (`lot_rows`);
  - codes 0 and 1 forming one run;
  - the big-endian leading word, and the same bytes read with flag 0x10;
  - the 0xa1/0xd5 fix-up;
  - versions -1 and -2;
  - the `CST` fallback, with text outside the carets skipped;
  - `STR#` 1 taking precedence over `CST`, even when it is empty;
  - a file with neither.
- Unit tests in `neighborhood.rs` check the bytes of the 0xa1/0xd5
  replacement (and that version -1 keeps them), and the `CST` caret pairs:
  an empty pair is a row and an unclosed tail is dropped.

## Residuals

| # | Owner | What | 1.91 addresses |
|---|-------|------|----------------|
| R1 | sims-vm | **Wall-clock appearance purge.** Entering Live Mode (mode change `0x4cea5d`, mode 2) calls `0x4ceabd` → `0x5a0585`. That walks both registry tables (`0x5a05a0` for +0x14, `0x5a05f3` for +0x28) through `0x5a397d` → `0x5a39ab`, which frees an appearance and clears its +0x30 and +0x2c. The test `0x59559f` purges an appearance whose refcount is 1, that has no users, and whose release time +0x34 plus `[0x6d1a7c]` = 0x9c400 ms is before now. Release `0x595536`/`0x595585` sets +0x34 from the `GetTickCount` clock `0x6e54e0` (`0x473509`, import `0x666400`). After a purge, the next lookup decodes the `.bcf` again and repeats its skeleton random draws. The port never purges. Because the purge runs on the wall clock, the deterministic simulation keeps it out on purpose. The Scenario 2 ADR is right that skeletons are never purged; this is a reload through an appearance. | `0x4cea5d`, `0x4ceabd`, `0x5a0585`, `0x5a05a0`, `0x5a05f3`, `0x5a397d`, `0x5a39ab`, `0x59559f`, `0x595536`, `0x595585`, `0x6d1a7c`, `0x6e54e0` |
| R2 | sims-vm | `primitives/animate.rs` decides `bound` with `clip.motions > 0`. `Clip::binds(skeleton)` is the exact 1.91 rule. They agree on every shipped clip and skeleton (item 2), so switching changes no hash. | `0x597b41..0x597bb4` |
| R3 | sims-render | The neighborhood string reader (`native_us_entries`) does not read 0xa1 as `o` or 0xd5 as `'` in length-prefixed rows. It also falls back to `CST` when `STR#` fails to parse, where 1.91 falls back only when `STR#` is absent. No shipped file hits either case. | `0x4700f5..0x47010b`, `0x4702f9` |
| R4 | sims-content / sims-vm | A catalog that exists but does not decode resolves to `Unknown`, which fails loudly, where 1.91 treats it as a miss (item 1). This is deliberately cautious. | `0x5a3965` |
| R5 | sims-formats | The BCF skeleton decoder (`avatar.rs`, `read_skeleton`) rejects a skeleton with two bone names that differ only in case, because its duplicate check lowercases them. 1.91 gives such names separate slots (`0x599042..0x599071`). `Skeleton::bone`, `Clip::binds` and `rig::bone` are exact for every skeleton the decoder accepts. No shipped skeleton has such a pair. | `0x599042..0x599071`, `0x431726` |
