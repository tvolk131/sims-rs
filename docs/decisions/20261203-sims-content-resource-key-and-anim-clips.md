# The object cache keys files by name; equal-rank clips keep the first read

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:** `crates/sims-content/` only.
- **Closes:**
  - item 16 of `docs/legacy-mining-audit.md`, the object resource-cache
    identity;
  - two residuals of `20261203-sims-content-paths-and-name-map-parity.md`
    (`#739`): "Clip playback paths" (download folders split at `;`) and
    "Clips defined twice at one rank".
- **Amends:** that entry's "Clips defined twice at one rank". Two download
  folders, or two catalogs in one folder, defining one clip differently no
  longer refuse it: the one read first is kept.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. The ratchet's 28
scenes are byte-identical and `ratchet.txt` is unchanged. The Complete
Collection registers the same objects, semi-global links and clips as
before (see "The install").

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

| Item | Where | 1.91 | Result |
| --- | --- | --- | --- |
| Cache key | `catalog::cache_key_bytes` | `0x411b1b` → `0x41211a`: name after the last separator, 31 bytes (`0x46f748`), in the code page's bytes | **Ported** |
| Key comparison | `cache_key` lowercases | `0x411d04` → `0x46f874`: A–Z ignore case | **Ported** |
| A second file of a held name | `register_scanned` | `0x411bbf` gives the held file; `0x43b9d6..0x43ba0b` skips its registered definitions | **Ported**: adds nothing |
| A file that registers nothing | `register_scanned` | released at `0x43ba46` | **Ported**: not held |
| `a.b.iff`, empty name | `register_scanned` | `0x465949` → `0x46aff9` refuses an extension other than `.iff` | **Ported**: registers nothing |
| Semi-global link | `register_scanned` | `0x43bc68` asks the cache for `GameData/Global/<name>` | **Ported**: a held file of that key is the link; only that folder's file, read, is held |
| Order of the checks | `register_scanned` | the cache is asked (`0x411bbf`), then the file opened (`0x465949`) | **Ported**: a held key, then the name, then the file's contents |
| `Global.iff` | `build_with_pool` | `0x43b59f`, key `Global`, held for the whole run | **Ported** |
| Download folders with `;` in the clip library | `Animations::load`, `library_folder_rank` | `0x5835ed` joins with `;`, `0x5c2f41` splits | **Ported**, pieces under `Downloads` too |
| Two definitions of a clip in one file | `Animations::load` | `0x5a25a3` finds it; `0x59ed2c` destroys the new one | **Ported**: first kept |
| Equal-rank clips across files | `first_on_search_path` | the same test, across files in read order | **Ported**: first read kept |
| Equal-rank `.bcf` files of one name | `Animations::load` | `0x5c11d6` reads the first folder's | **Ported**: in read order |

## The object cache

- **Registering a file.** `0x43b89c` strips the file's `.iff` (compared
  ignoring case, `0x6c2658`), lowercases the directory and name (A–Z,
  `0x46f8f7`) and asks the cache for it (`0x43e44b`). It walks the file's
  OBJD resources (`0x43b999..0x43ba3c`) and skips any `(file, ID)` pair
  already registered (`0x43b9d6..0x43ba0b`). When nothing registered, it
  releases the file (`0x43ba46`), and a reference count of 0 destroys it.
- **The key.** `0x411b1b` keeps the name after the last `\` or `/`
  (`0x41211a`) in a 32-byte string, so `0x46f748` truncates it to 31
  bytes. The directory is not part of the key. The name is in the bytes
  1.91 holds: a loose file's as the ANSI listing gives them
  (`index::disk_name`), an archive member's as stored, so an `é` is one
  byte.
- **The lookup.** `0x411bbf` looks the key up first. A hit gives the held
  file, from whatever directory it was opened. So a second object file
  whose name matches a held one ignoring case, or shares its first 31
  bytes, gets the first file back, and every definition in it is already
  registered. It adds nothing.
- **Opening.** A miss opens the path (`0x465949`). `0x46aff9` adds `.iff`
  to a name without an extension and refuses any other extension. A file
  named `a.b.iff` asks for `a.b` and is never opened. Neither is a file
  named `.iff`. The lookup comes first, so a dotted name whose key is
  held gets the held file.
- **`Global.iff`.** `0x43b59f` acquires it at startup under the key
  `Global` (string `0x6c0a60`) and never releases it.
- **Semi-globals.** For each registered OBJD, `0x43ba52` reads the file's
  GLOB name (C or Pascal string, lowercased) and asks the cache for
  `GameData/Global/<name>` (`0x43bc68`). That path goes through the same
  lookup, so a held object file of that name is the link, wherever it is.
  On a miss the port opens the file that path names: in `GameData/Global`
  itself (a loose file or a member of one of its archives), or in the
  folder under it that the name names. Only if there is none does it
  search further, as before, where 1.91 finds nothing. It holds the
  linked file only when the linking file registered a definition, the
  file is the one that path names, and it reads.
- **The port's diagnostics.** A file the cache refuses gives "the object
  cache cannot open a file of this name". A file whose key is held by
  another gives "the object cache already holds … under this name". Each
  registers nothing, not even its GLOB link. Every file is still scanned
  ahead, in parallel, but these two outcomes take the place of any read
  or parse error the scan found.
- **Per-file IDs.** The `(file, ID)` test never skips one of a file's own
  definitions. `Iff::add` replaces a resource with the same type and ID,
  so a file holds one OBJD per ID.

## The clip library

- **`;` in a download folder.** `0x5835ed` builds the skeleton,
  animation and index path lists by joining folders with `;`, and
  `0x5c2f41` splits them there, as `#739` found for the outfit lists. The
  index list (`0x5844a2`) has its trailing `;` trimmed at `0x584477`.
  These are the lists `mount_avatar_paths` already builds. `Animations::load`
  now ranks a clip or sample file by those pieces whenever a download
  folder holds a `;`. Each folder takes the first list that holds it, as
  a piece or as itself, so an indexed `w;Extra3` puts `Downloads/w` on the
  index path even without an index of its own. A piece that names no
  mounted folder ranks off the path.
- **One file defining a clip twice.** Per clip read, `0x59ebe9..0x59ed51`
  looks the name up (`0x5a25a3`). An absent name is inserted
  (`0x5a1ef4`). A present one is filled (`0x5a2549`) only while it is a
  placeholder (byte `+0x30` clear and `[ebp+0x20]` zero); otherwise the
  new clip is destroyed (`0x59ed2c`). So the first definition in a file
  is kept.
- **Two files of equal rank.** The same test runs across files, so the
  clip read first is kept. Files are read in registry order: the static
  folders, then the loose download providers reversed (`0x5842a5`).
  Within a folder, files come in file-map table order (`0x5c1a7d`, hash
  `0x5b8ef9` over 193 buckets). `Animations::load` replays that order
  with `resources_with_dir` only when two equal-rank files disagree. A
  file the registry does not list counts as not read. If none is listed,
  the clip is still refused. Clips added with `insert` are read in the
  order they were added.
- **Two `.bcf` files of one name.** Of a file name several registry
  folders hold, only the first folder's file is read (`0x5c11d6`). When
  two such files share a rank (download folders), the replayed read order
  picks it, before any tie is resolved. Files the registry does not list
  keep the walk order, as before.

## The install

The Complete Collection install was scanned with a throwaway test before
this change:

- 1,197 IFF files. No two share a cache key, and no name has a second
  extension. 5 names are over 31 bytes with their extension, but each is
  distinct within its first 31 bytes.
- 5,289 object definitions; none in the `GameData/Global` mount. No file
  was skipped for a held key, and all 22 semi-global links resolve to the
  same files as before.
- 7,950 clips. 35 are defined in more than one file, 1 of them
  differently, and the ranks settle it. No clip ties at equal rank, and no
  file defines a clip twice.

`the_installed_files_each_open_as_themselves` keeps the first point: with
`SIMS_INSTALL` set, the base game and each neighborhood's `Characters`
folder give no object-cache diagnostic.

## Residuals

- `import_wardrobe::download_providers` does not model the cache. A
  download object file shadowed by a held name still lists its outfits.
- The port scans `GameData/Global` for object definitions. 1.91 does not.
  The install has none there.
- `0x43ba52` checks OBJD `+0x20` against the flag at `[esi+0x1240]`
  before registering. That filter is not ported here.
- A file named `<name>.iff.iff` asks for `<name>.iff`, an IFF name, so
  1.91 opens the sibling file `<name>.iff`. The port refuses it.
- The port gives a folder one place on the library's paths. With a `;`
  split, a folder can be on both lists: an indexed `Downloads/P` that
  `P;Extra` also puts on the registry's list, or `GameData/Animation`
  named by a piece. The port ranks it by the first list holding it and
  does not also read it in the other pass. No install has a `;` folder.
- Equal-rank ties in the index pass stay refused.
- Equal-rank sample (`.cfp`) ties are unchanged.
- `Assets` does not split download folders at `;`.
- `sims-vm`'s `splice_character_catalog`
  (`crates/sims-vm/src/lifecycle/store.rs`) adds a stored neighborhood's
  character files to a built catalog without the cache. It falls back to
  a full build when a character file's name matches a base file name
  ignoring case. It still splices a dotted name, a name sharing only its
  first 31 bytes with another, and a GLOB name ending in `.iff`, which a
  full build treats as above. No installed character file has such a
  name. That crate is out of this change's scope.
