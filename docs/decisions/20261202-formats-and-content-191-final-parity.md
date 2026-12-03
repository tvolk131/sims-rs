# Formats and content 1.91 final parity

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-formats/src/iff.rs`
  - `crates/sims-content/src/{assets.rs, index.rs, neighborhood.rs, ui_graphics.rs}`
  - `crates/sims-content/tests/integration/neighborhood.rs`

This closes the last "unverified" notes in `sims-formats` and
`sims-content`, and the download-folder residual that #694 left open.
Each item is marked as one of:

- **Fixed:** now matches 1.91, with a test that needs no install.
- **Verified:** the port already matched; the docs now give the addresses.
- **Kept:** intentionally different from 1.91, with the reason.

All addresses are Complete Collection 1.91, read from
`cache/harness-runtime/sims-image-00400000.bin`. No game names or
strings are quoted. `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION`
stays 12. No other crate is touched.

## Summary

| Item | Status |
| --- | --- |
| 1. IFF: deleted chunks, replaced chunks, a map listing a map | **Verified** |
| 2. IFF: map entry vs. chunk header | **Kept** (stricter) |
| 3. `UIGraphics`: loose file vs. archive member | **Verified** |
| 4. Lot zoning file and rows | **Verified**; 99-byte / NUL row cut **Fixed** |
| 5. `disk_name`: ANSI names | **Verified** |
| 6. `sorted_entries`: listing order and archive tie-break | **Verified** (the sort stands in for the system's order) |
| 7. FAR 1a member sizes | **Kept** (rule documented; needs other crates) |
| 8. Download folders (0x43bdc5) | Doc **fixed** and rule documented; the folders' order stays a residual |

## 1. IFF resource table (Verified)

The open is 0x41c252 and the resource-map reader 0x41be90. Keys are
(type, ID, high byte of the flags); 0x41d92b compares exactly those.

- **Without a map** (loop at 0x41c506):
  - A deleted chunk (flag 4) only adds its size to the free count
    (0x41c542). It never enters the table, whatever its key.
  - The table insert 0x41b886 hands back the entry already there for a
    key (0x41b975). The open then overwrites that entry's offset, flags
    and label (0x41c57f..0x41c5db). So a later chunk replaces an earlier
    one in its place.
- **With a map:**
  - The reader empties the table first (0x41bee7).
  - It keeps the first entry of a key: the insert 0x41de34 returns the
    existing node without changing it.
  - The open then looks up (`rsmp`, 0, 0) (0x41c4c2). If found, it
    empties the table (0x41c4ce) and reads the chunks as if there were
    no map.
- **Either way**, the open drops the `rsmp` type at the end (0x41c5f8).

## 2. IFF map entry vs. chunk header (Kept)

1.91 takes a resource's ID and flags from the map entry (0x41b7cb,
0x41bfdd). It reads the chunk header wherever the entry points, and
checks only its type (0x41d313, 0x41d33b). So:

- A chunk whose ID or high flag byte differs from its entry is read
  under the map's key.
- An entry pointing at another type fails when it is read. One pointing
  inside a chunk is read if a header of its type happens to be there.

The port refuses such a map (`map_error`), and `Iff::chunks` keeps each
chunk's own ID. Matching 1.91 would make a chunk's reported ID differ
from its header in three scanners (`parse`, `scan_types`,
`scan_types_from_reader`). No file of the install has such an entry.

1.91 also fails the whole open (-0x2f) when the header's map offset does
not land on a live `rsmp` chunk. The port instead reads the chunks
without the map and records `map_error`. That is unchanged.

## 3. `UIGraphics` lookup (Verified)

- The bitmap loader 0x5a578d takes the path from the tables (0x5a3f89)
  and opens it through the game's file table.
- Startup mounts `UIGraphics`, with its subfolders and archives, into
  that table (0x4f2db4 → 0x5b942d → 0x5ba5d8).
- The table's keys ignore ASCII case and take `/` as `\` (0x5b96c8,
  0x5b983d).

A loose file wins over an archive member of the same name, in any
listing order:

- A loose file overwrites the entry where it stands and clears its
  in-archive flag (0x5ba8ea).
- A member is added only when its name is absent (0x5ba062).
- The open 0x5b94ae reads from an archive only for an entry with that
  flag. It opens anything else on disk (0x5b9594).

1.91 finds the `.RT` tables by a wildcard listing (0x4f2c6f), so it reads
them in hash order rather than the port's `TABLES` order. The port
refuses an ID that two tables give, in one language, paths that differ
beyond case. Table order still picks the spelling when two tables give
paths that differ only in case.

## 4. Lot zoning (Verified; row cut Fixed)

The name lookup 0x415336 has entries for both the neighborhood's zoning
file (id 11) and a master zoning file (id 12). Id 11 is asked for only
by the reader (0x424eec) and the writer (0x42baaf). **Id 12 is never asked
for**, so 1.91 reads no `GameData` file and has no fallback.

The reader:

- **Where:** the file sits in the folder of the neighborhood's
  `Neighborhood.iff` (0x4120af).
- **Missing data:** a missing file, or one where neither STR# 1 nor
  its `CST` fallback loads, gives no rows and no pack lots (0x424f25).
  `sims-content` does not read the `CST` fallback (see Residuals).
- **Strings:** STR# 1 is read in language set 0 (0x47030f). For
  version -3 that keeps language codes 1 and 0; the port's parse files
  code 0 as 1. The loader files version -3 strings by language run
  (0x46ffcc), so a later run of language 1 can come before an earlier
  one. `zoning_rows` reads rows in file order (see Residuals).
- **Rows:** each row is copied with a 99-byte `strncpy` (0x424fb9),
  which also stops at a NUL. A row without a comma is skipped
  (0x424fd6).
- **Zones:** the zone is lowercased, then searched for the residential
  word and then the community word (0x424fec..0x424ffa).
- **Lookup:** 0x42b9e3 returns the first row for a lot. The pack's lots
  are appended after the file's rows (0x4250d8).

**Fixed:** `zoning_rows` now cuts each row to 99 bytes
(`ZONING_ROW_BYTES`) and at its first NUL. A zone word past byte 99, or
after a NUL in a length-prefixed row, is not seen. The test covers:

- a row ending at byte 99, and one running past it;
- a length-prefixed row holding a NUL;
- a language-0 row.

## 5. Names on disk (Verified)

1.91 lists folders with FindFirstFileA and FindNextFileA (imports
0x666190 and 0x666194, called at 0x5ba63a and 0x5ba911). Names therefore
arrive in the system's ANSI code page. On a Western Windows that is
Windows-1252, the encoding `disk_name` uses. The install has no name
outside ASCII.

## 6. Listing order (Verified)

1.91 never sorts a listing. The scan 0x5ba5d8 takes the entries in the
order the system returns them. On NTFS that is the upcase name order.
`sorted_entries` reproduces it for ASCII names. It does not fold case
outside ASCII, and the install has no such name. That order decides two
things:

- **Bucket order:** a new name goes at the head of its file-table bucket
  (0x5bb4c1).
- **Shared member names:** a member whose name is already there is not
  added (0x5ba062, 0x5bb4a0). So when two archives hold one name, the
  archive listed first supplies it, as `Directory::add` does.

## 7. FAR 1a member sizes (Kept)

The only archive reader is 0x5b9dbc. For each directory entry it reads
the two sizes, the offset and the name. It keeps the **first** size as
the member's byte count (0x5b9faa, stored at 0x5ba1f7). It reads the
second at 0x5b9fbf and never uses it again. Nothing is decompressed, and
the two sizes are never compared. So 1.91 lists a member whose sizes
differ and reads that many raw bytes.

The port still leaves such a member out as "compressed", with a
diagnostic. The two member loops now share `index::listed_members`, and
its doc gives this rule. Porting the rule was tried and backed out:

- **`sims-vm`:** `program::resources` takes any member left out to mean
  the archive may hold a component of a set. Its integration test
  (`program.rs`, the `other.iff` fixture) relies on that. Listing the
  member changes that answer.
- **Memory:** `far::directory` bounds only the second size. Sizing by
  the first would let small entries name large, overlapping or repeated
  ranges. An inline (in-memory) archive mount copies each one eagerly,
  with no limit on the total.

None of the 90 Complete Collection archives has an entry whose sizes
differ.

## 8. Download folders (doc fixed; order residual)

- **0x43bdc5** walks the object records in scan order. It keeps those
  whose flags +0xb4 & 0xc are 8. That is source kind 2, the `Downloads`
  scan, set at 0x43bd07. From each kept record it takes the folder of
  its `.iff` (0x4120af, trailing separator kept), and it skips folders
  already listed, ignoring case (0x46f874).
- **0x584166..0x5842b4** walks that list from last to first.
  - A folder holding `<its name>.ndx` is passed over (0x584267).
  - Any other folder is appended to the registry path and erased from
    the list (0x5842a5).
- **0x584431..0x584468** then appends the folders left in the list to
  the index path, in forward order, after `GameData\Animation`.

#694's ADR and the `Search::rank_indexed` doc said the indexed folder
is removed. In fact the unindexed one is removed after going on the
registry path. The doc is corrected. The net effect is what #694
described.

**Residual:** the port still gives every download folder of one class
(indexed or not) the same rank, and classifies a folder by its files. 1.91 orders the folders by the first
object file the `Downloads` scan loads from each. That scan is
depth-first, recursing into a subfolder when it meets it, and skips
`*.dir` folders (0x43a436). Porting the order needs the object scan
inside `Assets::scan`, as #694 noted, and that crosses into the
simulation's object catalog.

## Residuals

- **FAR member sizes** (item 7): 1.91 lists a member whose sizes
  differ and reads it by its first size. Porting that needs, together:
  - `sims-vm`'s set check and its test updated;
  - `far::directory` bounding the first size, and a limit on the total
    an inline mount copies;
  - the other crates' FAR readers moved to the first size: `sims-audio`
    (`files.rs`), `sims-antics`' inputs, and `sims-vm`'s caf and outfit
    readers.
- **`far::manifest_offset` and `far::directory`** check the signature,
  the version and every entry's second size against the file length.
  1.91's 0x5b9dbc checks none of these. It also keeps the members read
  before a failed read. The port's checks are kept as safety bounds.
- **`CST` fallback:** the string loader 0x4702f9 retries a missing
  STR# as a `CST` chunk of the same ID. `sims-content`'s zoning does not.
  `sims-render`'s own neighborhood reader does.
- **Language runs:** version -3 strings are filed by language run
  (0x46ffcc). `StringTable` keeps file order, so a zoning file that
  splits its language-1 rows into several runs can resolve a repeated
  lot differently. `sims-render`'s reader follows the original's order.
- **`GetZone`:** lot 0 counts as residential and a missing lot as 0
  (0x42b9e3). That belongs to the zoning callers outside
  `sims-content`.
- **Download folder order** (item 8).
