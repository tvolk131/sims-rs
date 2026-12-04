# sims-content: the object cache's names, numbered clip files, `Assets` split at `;`

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-content/src/{catalog.rs, import_wardrobe.rs, animations.rs, assets.rs}`
  - `crates/sims-content/tests/integration/{catalog.rs, cc_resilience.rs}`
  - this ADR
- **Follows:** the residuals that
  [#739](20261203-sims-content-paths-and-name-map-parity.md),
  [#748](20261203-sims-content-resource-key-and-anim-clips.md) and
  [#769](20261204-legacy-sims-content-resampler-portrait-and-rescan-audit.md)
  left in `crates/sims-content/`. This record ports the ones that stay
  inside the crate, and records the exact boundary of the rest.

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` 12 and `ALBUM_FORMAT` 2. No
public API changes. The Complete Collection catalog still registers 5282
objects, and the ratchet's 28 scenes and
`crates/sims-game/tests/ratchet.txt` are unchanged.

All addresses are Complete Collection 1.91, read from
`cache/harness-runtime/sims-image-00400000.bin` (base 0x400000).

## Summary

| Item | From | Status |
| --- | --- | --- |
| `<name>.iff.iff` and the other names 0x46aff9 cannot open as themselves | #748 | **Fixed** |
| `GameData/Global` scanned for definitions | #748 | **Fixed** |
| `import_wardrobe`'s download providers ignore the object cache | #748 | **Fixed** |
| `Animations::load`'s dedup by file name does not know numbered `.bcf` names | #739 | **Fixed** |
| `Assets` does not split at `;` | #748 | **Fixed** |
| A folder on both library lists | #748 | **Residual**, boundary below |
| 0x5a39d2's lazy index clips | #769 check | **Kept eager**, boundary below |

## Addresses

| Address | What it does |
| --- | --- |
| 0x43c609 | The object scan: `GameData/Objects`, `UserObjects`, the people of `UserData`, `Downloads`, then each expansion's object folder. It never scans `GameData/Global`. |
| 0x43e44b | Opens one scanned file through the object cache. |
| 0x411b1b → 0x41211a | The cache key: the name after the last separator, lowercased, at most 31 bytes. |
| 0x411bbf | Looks the key up first. A held key gives the entry already open. |
| 0x465949 → 0x46aff9 | Opens a new entry by its extension. Only the last `.` counts: a name with no extension opens itself, a last extension of `.iff` opens the name without it, and anything else opens nothing. |
| 0x43b9d6..0x43ba0b | The (file, ID) test compares the cache entry, not the path. |
| 0x43ba46 | Releases an entry that registered nothing. |
| 0x43bdc5 | The download providers: the folders of the download files whose entry registered a definition. |
| 0x5c11d6 | Lists a folder's files once per (name, ID): `_<id>_name.ext` under `name` and the ID, any other file under its own name and 0x80000000. |
| 0x5c1f62 | Opens a numbered entry: `dir\name.ext` first (0x5c1fbc), then `dir\_<decimal id>_name.ext` (0x5c200f..0x5c2049), otherwise nothing. |
| 0x5835ed → 0x5c2f41 | Joins the library's path lists with `;` and splits them again. |
| 0x413ccc → 0x41505c | Joins the texture folders with `;` and splits them again, without mounting what the split adds. |
| 0x5a39d2 | Loads one lazy index catalog. |
| 0x5a3a75 → 0x5a3aa3 | Releases a lazily loaded catalog. |

## The object cache's names (Fixed)

`Catalog::build_with_pool` now registers each scanned file the way
0x43e44b opens it. The file name decides which of three things happens
(`catalog::opens`):

- **No extension, or a last extension of `.iff`** (stripped once): the
  file opens as itself.
- **A name that still ends in `.iff` after that** (`chair.iff.iff`):
  0x46aff9 opens the sibling `chair.iff` under a new entry keyed
  `chair.iff`. That entry registers the sibling's definitions, so the
  file's own definitions are never read. When no sibling reads, a
  diagnostic names the file.
- **Any other dotted name** (`lamp.v2.iff`): it opens nothing, and a
  diagnostic says so.

A key the cache already holds adds nothing, and a diagnostic names the
entry that holds it. That includes a key that leads back to a file
already registered. The key keeps 31 bytes, so `<31 bytes>.iff` and
`<31 bytes>.iff.iff` key alike, and the alias opens that same file. The
entry's (file, ID) test lets the file register only once. The FAR index already drops a second name that
differs only in case, so that case never reaches the cache.

`GameData/Global` files are still scanned, but only so a `GLOB` link
knows whether its semi-global reads. They are not registered, because
0x43c609 never scans that folder. The Complete Collection has no
definition there, which is why its count does not move.

Tests: `catalog::a_name_ending_in_iff_twice_opens_its_sibling`,
`catalog::a_long_name_and_its_iff_iff_alias_register_once` and
`catalog::definitions_in_the_global_folder_are_not_registered`.

## Download providers honor the cache (Fixed)

`download_providers` used to make a folder a provider whenever one of
its `.iff` files held a registrable definition. Now, when a download
file's name is one the cache does not open as itself, or when its key
collides with an object or global file or with another download file,
the scan is replayed through `Catalog::build_with_pool`. Such a file is
not read by the direct scan either, since 0x43e44b never opens it: a
broken file shadowed by a held key does not fail a strict load. The providers
are then the folders, in catalog order, of the download files that
registered something. A replay that fails is recorded as a diagnostic
under `Downloads`.

The replay runs only in that case. The Complete Collection has no such
download file, so the replay costs it nothing.

One fixture changed. In
`cc_resilience::a_semicolon_in_a_download_folder_name_splits_the_avatar_search_path`,
two download folders each held a `Chair.iff`. Under 0x411b1b the second
one adds nothing and its folder stops being a provider, so the fixture
renames it to `Sofa.iff`.

Test: `cc_resilience::a_download_file_the_object_cache_does_not_open_as_itself_adds_no_provider`.
It checks a shadowed name, a shadowed file that does not parse, a dotted
name, an `.iff.iff` with and without its sibling, and a passed-over OBJD.
It fails without the replay.

## Numbered clip files (Fixed)

`Animations::load` kept only one registry `.bcf` per lowercase file
name. 0x5c11d6 lists by (name, ID) instead, and 0x5c1f62 opens a
numbered entry from its own folder. The dedup now follows that listing
(`import_wardrobe::listed_as`), in the same order as before (rank, then
the registry's reading order, then the walk):

- The first file of each listing is read.
- A numbered one opens its folder's plain twin if that reads. Otherwise
  it opens `_<decimal id>_name.bcf`, which `numbered_stems` shares with
  `numbered_source`. Otherwise nothing is read.
- So `_5_twin.bcf` beside `twin.bcf` reads `twin.bcf`.
- `_007_pad.bcf` reads nothing, because 0x5c1f62 asks for `_7_pad.bcf`.
- `_-2147483648_x.bcf` is numbered, though its ID is the one a plain
  file lists under. 0x5c200d then drops the prefix, so both names
  0x5c1f62 tries are `x.bcf`, and without one nothing is read.
- When two files are listed alike at one rank, the registry's reading
  order is replayed (`registry_read_order`). It places each file the
  listing lists, whether or not it opens (`listed_files`). A first entry
  that opens nothing therefore still holds its listing against a later
  file the walk meets first.

A full replay of `resources_with_dir` was tried first and rejected. The
replayed registry path holds only provider folders, so the replay also
drops plain `.bcf` files in download folders that the model keeps on the
path.

Tests: `cc_resilience::a_numbered_registry_file_is_read_as_the_registry_opens_it`
and
`cc_resilience::a_numbered_registry_file_listed_first_holds_its_listing_though_it_opens_nothing`.

## `Assets` splits at `;` (Fixed)

`Assets` now ranks folders the way `Animations` already did since #748
(`assets::library_folder_rank`, now shared):

- **Library paths.** A download folder whose name holds a `;` is on no
  library path.
- **Pieces.** When `Assets::scan` finds such a folder, it replays the
  search paths (`mount_avatar_paths`). The folders the name splits into
  (`path_pieces`) rank as download folders do, on the index's path when
  the index list holds them first. Their person files are added, even
  in a folder no `SOURCES` entry names, such as `Extra/`.
- **Texture path.** It splits the same way (`texture_folder_rank`,
  `texture_pieces`). A piece is on that path only when its folder is
  mounted by the time textures are looked up.
- **Failure.** If `Install::detect` or the replay fails, a diagnostic
  records it, and the split folder stays on no path.

`Assets::rank`, `path_of`, `find_in`, `find_on_path` and the sort of
`sources` all go through these ranks.

A piece shares the download folders' one rank. Among download folders,
files keep the order they were found in, and a piece outside `SOURCES`
is found after them all. That is the approximation the module docs
already state: 1.91 orders the download folders by their object files
(0x43bdc5), and the port does not.

Test: `cc_resilience::a_semicolon_in_a_download_folder_name_splits_the_person_file_paths`.

## Residuals and boundaries

- **A folder on both library lists.** A piece of a split name can land
  on the registry's list through one download folder and on the index's
  list through another, indexed one. 1.91 then reads that folder on both
  passes: its `.bcf` and `.cmx` files on the registry's path and its
  `.ndx` catalogs on the index's. The port gives every library folder one
  rank (`pieces` keeps the first list, the registry's), so the index's
  view of such a folder is missing.

  Porting it means giving a file two places throughout `Animations` and
  `Assets::path_of`, and that is not cleanly bounded. It needs two `;`
  download folders sharing a piece, one of them indexed. Reopen it if
  such an install turns up.
- **0x5a39d2, lazy index clips. Eager loading is kept.**
  - **What 1.91 does.** 0x5a39d2 joins the entry's folder (+0x10) and
    catalog name (+0x1c) (0x412a3e) and opens the file
    (0x5b8f64/0x5b94ae). If the file opens, it reads the catalog into
    the registry (0x59e60e, with 0x6f76bc set around the call). Either
    way it then marks the entry attempted (+0x2c = 1). The lookup
    (0x5a03e4) returns the clip, or null.
  - **Why eager matches.** A catalog that is missing or does not read
    gives a null clip both ways. A catalog that reads gives the same
    clips, because the port already keeps a clip read twice at its first
    reading (0x59ed2c, #748).
  - **Where eager differs.** There are two differences. When two index
    catalogs define one clip, the lazy fill order depends on which clip
    is asked for first. And 0x5a3a75 → 0x5a3aa3 can release a loaded
    catalog (clearing +0x30 and +0x2c) so it is read again later.
  - **Boundary.** The release is not visible while the files do not
    change on disk. The fill order is visible: two unchanged catalogs
    defining one clip can give it different definitions, depending on
    which clip is asked for first. The Complete Collection has no clip
    that two index catalogs define.
- **Download providers from `UserData` people.** The provider replay
  builds the catalog from the install index. It does not replay the
  people of `UserData`, which come before `Downloads` in 0x43c609, so a
  download file shadowed only by such a person's file still provides.
- **A numbered clip's place in the reading.** In 1.91 a numbered
  `.bcf` that opens its plain twin reads the twin at the numbered
  entry's place in the listing. The port reads the twin at its own
  place. The two differ only when another `.bcf` listed between them
  defines one of the twin's clips (a clip read twice keeps its first).
  The fix is to carry the opening position into the animation items,
  which this change does not do.
- **A key released before a download asks for it.** The direct provider
  scan skips a download file whose key an object or global file uses.
  But 1.91 releases an object file that registers nothing (0x43ba46), so
  a later download of that name is opened after all. The replay still
  gives the right providers. What is lost: if that download does not
  parse, the strict load does not fail and the lenient load records no
  diagnostic, because the catalog replay records no read error under
  `Downloads`.
- **Folder names that are not UTF-8.** `assets::folder` converts folder
  names lossily, so sibling and piece lookups could join two folders
  whose raw names differ in bytes that are not UTF-8. APFS and NTFS store
  Unicode names, so no supported install has such a folder. File names
  are compared as raw bytes.
- **`sims-people`'s direct ranks.** A few `sims-people` call sites rank
  with `Search::Skins.rank(folder)` rather than `Assets::rank`, so they
  do not see the split. They are outside this crate.
- **Remaining #739 items.** These are unchanged:
  - `0x5c2f41`'s callers outside the crate;
  - an empty avatar list;
  - when the texture cache reads a new entry;
  - the two open branches of `0x5c22f0`;
  - the ID-only path of `0x5c1f62`.

  `Animations::load` now checks whether a numbered entry's plain twin
  reads, as `numbered_source` does. A listed but unreadable twin
  elsewhere keeps its #739 status.
- **#748's other items.** These stay as they were:
  - equal-rank ties in the index pass and among samples;
  - `sims-vm`'s `splice_character_catalog` bypassing the cache.

## What would reopen this

- A capture showing 1.91 registering a definition from `GameData/Global`.
- A capture showing it reading a numbered `.bcf` other than as above.
- An install with a folder on both library lists.
- A clip two index catalogs define.
