# sims-content splits its search paths at `;`, and skips a numbered catalog 1.91 cannot open

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-content/src/search_paths.rs` (new): `split` (`0x5c2f41`),
    `normalize` (`0x5c3136`) and `mount_key`
  - `crates/sims-content/src/import_wardrobe.rs`: `reparse`, wired into
    `mount_avatar_paths` and `appearance_paths`; `listing`,
    `listed_names`, `resources_with_dir` and `numbered_source`
  - `crates/sims-content/src/people/registry_load.rs` and `people.rs`:
    texture names come from `listed_names`
  - `crates/sims-content/src/index.rs`: `MountedFiles::has_directory`
  - `crates/sims-content/src/animations.rs`: doc notes on where clip
    names change case and on the clip table's replacement sites
  - tests: `search_paths.rs`'s unit tests and eight in
    `tests/integration/cc_resilience.rs`
- **Closes:** item 19 of `docs/legacy-mining-audit.md` (content-path
  residue: `0x5c2f41`, `0x5c3136`, `0x5c1f62`, `0x5a1ded..0x5a1ef4`)

Everything here was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`), from the disassembly only.
This ADR claims no new live-capture coverage. Every strict pin is
unchanged (see Verification).

## Search-path lists (`0x5c2f41`, `0x5c3136`)

Two callers in this crate's area build a string of folders and hand it to
the path-list constructor `0x5c2f41`:

- the avatar registry (`0x5835ed`) puts a `;` after each appearance folder
  (the statics, then the loose download folders in reverse), drops the last
  `;` and parses the string (`0x5842f1`). It does the same for the indexed
  folders (`<game data>Animation` when it exists, then each download
  folder with an index) at `0x5844a2`. Every parsed entry that is not
  mounted yet is mounted (`0x5b942d(path, 1, 1)`);
- the texture cache (`0x413ccc`) joins its folders with `;` and parses the
  string (`0x41505c`). It mounts nothing it gets back.

A download folder string is the directory of its object file, ending in a
separator (`0x43bdc5` through `0x4120af`). So joining and splitting
return the same folders unless a folder's name holds a `;`. The port now
does the same join and split (`import_wardrobe::reparse`). A download
folder `x;Extra` becomes two search folders, `x` and `Extra`. `Extra` is
mounted with its archives on the avatar lists, as `0x5b942d` does, and
only listed on the texture list. The tests
`a_semicolon_in_a_download_folder_name_splits_the_avatar_search_path` and
`a_semicolon_in_an_indexed_download_folder_name_splits_the_index_path`
cover the appearance and the indexed list.

An entry that names a folder already on the list is that folder, as it
went in. An entry already mounted is not mounted again: 1.91 asks the
mount table first (`0x58434e`, `0x5844ff`). Neither case checks the
entry's parts, so a folder that an archive member path files under a key
with a `.` part (`pack\.\x`) stays searched. The tests are
`an_archive_folder_with_a_dot_part_stays_on_the_search_path` and
`a_split_piece_already_mounted_is_searched_as_it_is`. A new entry's
folder is found on disk under the name whose mount key it is: read as
UTF-8 when that gives the key back (a lenient mount keys a name outside
Windows-1252 by its own bytes), else as Windows-1252. The test is
`a_split_piece_outside_windows_1252_is_found_by_a_lenient_load`.

The constructor, as `search_paths::split` ports it:

| What | Where | Effect |
| --- | --- | --- |
| A leading `;` | `0x5c2f6c..0x5c2f91` | an empty entry, not normalized; parsing starts at the next byte, with no white space skipped |
| An entry's first byte | `0x5c2f94..0x5c2fad` | copied before the `;` test, so `a;;b` gives `a` and `;b` |
| After each `;` | `0x5c2fef..0x5c2ffe` | C-locale `isspace` (`0x6369e8`) is skipped; a list's first entry keeps its leading white space, and trailing white space stays in an entry |
| The token buffer | `[ebp-0x120]` | 256 bytes |
| Each entry | `0x5c2fd0` → `0x5c3136` | normalized |

`0x5c3136` turns every `/` into `\`. It keeps an entry that is a drive
path (`isalpha`, `0x636915`, then `:\`, at least 3 bytes), starts with
`.\`, is `\\` followed by a letter, or is exactly `.`. Anything else gains
a leading `.\` (`0x6d2c60`). Then a `\` is appended unless one ends the
entry already. An empty entry becomes `.\`.

The port fails with `Unsupported` where 1.91's behaviour is not defined,
rather than guessing:

- an entry that starts at the end of the list: an empty list, a lone `;`,
  or a separating `;` with nothing but white space after it. The entry's
  first byte is then the terminator, and the copy reads past it. A `;`
  that starts an entry does not count: `a;;` gives `a` and `;`;
- an entry of 256 bytes or more, which overruns the token buffer;
- a byte from 0x80 to 0xfe where `isspace` or `isalpha` reads it:
  `movsx` makes it an index below the table. 0xff becomes `EOF` (-1),
  which the table holds, and is in neither class. `isalpha` reads the
  first byte of every entry 3 bytes long or more (`0x5c3167..0x5c3172`),
  before the `:` test, and the third byte after a leading `\\`;
- a NUL inside the list.

A download folder whose name ends in `;` is split into its name and the
`\` after the `;`, which normalizes to `.\\`. `mount_key` refuses that
entry's empty part. The test
`a_download_folder_name_ending_in_a_semicolon_is_refused` checks that both
the wardrobe and the avatar registry refuse it.

`search_paths::mount_key` maps a new entry to the key `MountedFiles`
files a root-relative folder under. It refuses an absolute entry, the root
itself, and a path with an empty, `.` or `..` part. The original would
read such a folder (relative to its working directory, which is the
install). The check is on the path's parts only: a symbolic link inside
the install is followed, as for any other mounted folder.

## The wildcard step of `0x5c1f62`

`0x5c1f62` opens a catalog for its readers (`.cmx` and `.bcf` at
`0x59f93d` and `0x59fa25`, `.ndx` at `0x5a02f0`, all through `0x5c1e89`).
For a numbered entry (`_<id>_name.ext`) it tries, in order:

1. the plain twin `dir\name.ext` (`0x5c1fbc`);
2. `dir\_<id>_name.ext`, with the ID formatted in decimal
   (`0x5c200f..0x5c2049`, opened at `0x5c2074`);
3. a disk search for `.\dir\_*_name.ext` (`0x5c20a7..0x5c2126`). When it
   matches, `0x5c1f62` opens the pattern string itself (`0x5c2147`), not
   the name it found.

No Windows file name holds a `*`, so for a catalog read from disk step 3
always fails, and `0x5c1f62` returns status 5. (`0x5c22f0` opens a
virtual-file stream through the file table instead (`0x5c231c`), where
an archive member could in principle be named so. See Residuals.) Its readers skip a stream that did not open: `0x59e746` tests
the stream state on entry and returns -1 (`0x59e766`), and `0x59f087`'s
first read fails, it logs (`0x4f6c43`, a debug-only log) and returns -1
(`0x59f0bb`).

The port used to fall back to the file the listing found. That differs
from steps 1 and 2 only when the listed name spells its ID differently
from the decimal form, such as `_007_`, or spells the ID `0x80000000`,
which means "no ID" (`_-2147483648_`). For that ID, `0x5c1f62` leaves the
prefix out of the second name too (`0x5c1fff..0x5c200d`), so both names
are the plain twin. Such a catalog is now left out (`numbered_source`
returns `None`). The tests
`numbered_catalog_whose_id_is_not_in_decimal_form_is_not_read` and
`numbered_catalog_whose_id_means_none_is_not_read` cover both.
The texture names (`0x40895a`) are only listed, never opened, so they
keep every entry (`listed_names`). There is nothing else to port in step 3.

## Skeleton and animation name maps (`0x5a1ded..0x5a1ef4`)

The skeleton map (registry `+0x00`), the clip map (`+0x14`, asked by
`0x5a03e4`) and the suit map (`+0x28`) are the same SGI hash table: hash `0x5b8ef9`, growth before the
duplicate test, and byte-for-byte equality (`0x5a27f2`). A record found
under a name already held wins (first read wins), unless the record found
is a placeholder that is not loaded yet (`+0x2c` clear) and the caller's
seventh argument is 0. Then the new one replaces it. The port already had
all of this, so this item needs no code:

- skeletons: first registration wins, with exact case (`people.rs`,
  `0x59f132`, `0x59f18c`), and the indexed pass skips a name already held
  (`0x59fd07`);
- clips: first read wins, and a placeholder is filled
  (`Animations::first_on_search_path`; `0x59ed15..0x59ed2f` and
  `0x59f511`, through `0x5a2549`). The skeleton table's sites are
  `0x59e8c0..0x59e8da`, through `0x5a2207`;
- suits: `file_table::SuitTable` (`0x5a1fb1`).

No caller that walks the skeleton or clip table in bucket order was
found, so the port keeps them in `BTreeMap`s. That search was not
exhaustive.

**Install scan (Complete Collection).** 5,590 `.cmx`, `.bcf` and `.ndx`
files and archive members, under 5,473 names. Of the 94 names found more
than once, 12 differ in their bytes: every pack's index file, and 11
`.bcf` catalogs that a pack and a later pack (or the shared folder, or a
download folder) both ship. The existing first-read-wins rank decides each
of them, as before. No `.cmx` in the install has a skeleton or an
animation section. There are no numbered `_<id>_` catalogs, and no `;` in
any folder name.

**Case.** The text `.cmx` reader lowercases each clip name as it reads it
(`_strlwr`, `0x64a536`, called at `0x596c4e` and `0x596e12`). The binary
`.bcf` reader (`0x596f4d`) keeps the case, and the lookup (`0x5a03e4`)
asks the table as it is. So the case-insensitive clip lookup that
`Animations::clip` takes from the original's trace has no source in the
content loader. The fold must happen on the caller's side. That code is
outside this crate and is not traced here.

## Verification

- `cargo test --release -p sims-content -p sims-people -p sims-vm
  --no-fail-fast` with every `SIMS_*` variable unset, and again with
  `SIMS_INSTALL`, `SIMS_UD2_AFTER` and the five Scenario captures set.
  Every strict Goth, import and Scenario pin passes unchanged.
- `cargo test --release -p sims-game --test ratchet` with `SIMS_RATCHET`
  as well: 28/28 `ratchet: ok`, and `ratchet.txt` unchanged.
- Mutation checks: with `reparse` disabled, the `;` tests fail; with the
  indexed list not reparsed, the indexed `;` test fails; with the fallback
  to the listed file restored, the `_007_` test fails; with folders
  already listed checked like new ones, the `.`-part test fails; with the
  `0x80000000` ID formatted, its test fails.
- `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` 12: nothing saved or
  sent changed.

## Residuals

- **Other callers of `0x5c2f41`.** The render side's light, mesh and
  camera paths (`0x5c4e0a`, `0x5c57ba`, `0x6321fa`) and `0x465c55`,
  `0x49b048`, `0x56f60d`, `0x5706b9` and `0x570b6f` parse lists too. They
  are outside this crate and were not checked.
- **An empty avatar list.** 1.91 hands its empty string to the
  constructor, which reads past the terminator. `reparse` keeps an empty
  list empty instead.
- **When the texture cache reads a new entry.** A `;` folder's pieces are
  mounted while the avatar lists are parsed. The port lists the texture
  names after all mounting, and whether 1.91's texture scan sees an entry
  that only the avatar parse mounted was not checked. No install has such
  a folder.
- **Clip playback paths.** `Animations::load` ranks the download folders
  itself and does not split them at `;`. A clip or sample file in a
  folder that only such a split names is not found there. No install has
  such a folder.
- **Clips defined twice at one rank.** Two catalogs in one folder, or in
  two download folders, that define a clip differently are refused by
  `Animations`. 1.91 keeps the one it reads first, in the file system's
  order. No install has such a pair at one rank.
- **The two open branches of `0x5c22f0`.** An eager `.cmx` is opened as
  a disk stream (`0x5c234f`), and `.bcf` and `.ndx` through the file
  table (`0x5c231c`). The port looks every candidate up in the file
  table. So for a numbered `.cmx` whose plain twin exists only inside an
  archive, the port reads the twin, while 1.91's disk open misses it and
  reads the numbered file. An archive member named `_*_name.bcf` could
  likewise satisfy step 3 for a virtual stream. No install has a
  numbered catalog.
- **A numbered twin that is listed but cannot be read.** The port tries
  the next candidate. 1.91 would open it and fail in the reader. This
  leniency predates this change and is kept.
- **The ID-only path of `0x5c1f62`** (a null name: a disk search, then
  open the name found) has no caller in this crate.
- **`Animations::load`** dedups `.bcf` catalogs by file name and does not
  know numbered names. The install has no numbered `.bcf`.
