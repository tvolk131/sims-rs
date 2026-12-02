# Content and people 1.91 parity

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-content/src/{assets.rs, animations.rs, catalog.rs, lib.rs, wardrobe.rs}`
  - `crates/sims-content/tests/integration/catalog.rs`
  - `crates/sims-people/src/{animation.rs, appearance.rs, lot.rs, lot/view.rs, raster.rs}`

This pass checks five places where `sims-content` and `sims-people` said
they were unverified against the original. Each is marked **Fixed**
(ported here, with tests), **Verified** (the port already does what the
original does; the doc now names the addresses) or **Follow-up** (left
open, with the reason).

All addresses are Complete Collection 1.91, read from
`cache/harness-runtime/sims-image-00400000.bin`. No game names or
strings are quoted; conflicts are given as counts.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
`crates/sims-game/tests/ratchet.txt` is unchanged.

## Summary

| Item | Status |
| --- | --- |
| 1. Search orders for textures, meshes, `.bcf` and `.cfp` | **Fixed** |
| 2. Semi-global `<name>.iff` lookup | **Verified** (test added) |
| 3a. Make New Character texture list: one entry per file name | **Verified** |
| 3b. Make New Character suit list | **Verified** |
| 3c. Clip and sample conflicts in `Animations` | **Fixed** |
| 4. A person's room light | **Fixed** (split tiles); rest **Verified** |
| 5a. `Camera::house_view` angles | **Verified** |
| 5b. A person's mesh depth against the lot's depth buffer | **Follow-up** |

## Path IDs

`0x415336(id)` names the install's folders. The IDs used below:

| ID | Folder |
| --- | --- |
| 0 | `GameData/` |
| 0x14, 0x15, 0x16 | `Textures`, `Textures2`, `Skins` (under `GameData/`) |
| 0x18 | `GameData/Global/` |
| 0x1b, 0x1d | `ExpansionPack/`, `ExpansionPack/ExpansionPackAssets/` |
| 0x44, 0x45, 0x46 | `ExpansionShared/` `Accessories`, `Skins`, `SkinsBuy` |
| 0x48, 0x49 | `ExpansionShared/` `Animations`, `Skeletons` |
| 0x52 | `TemplateNPCs/` |

Each later expansion has an Accessories, Skins and Animations ID: pack 2
0x20/0x21/0x23, 3 0x26/0x27/0x29, 4 0x2c/0x2d/0x2f, Deluxe
0x32/0x33/0x35, 5 0x38/0x39/0x3b, 6 0x3e/0x3f/0x41, 7 0x5c/0x5d/0x5f.
The shared folders and `TemplateNPCs` are added only when the edition
(`[[0x6e48bc]+0x66]`) is above 3.

## Decision 1: three search paths (Fixed)

The original looks person files up on three lists of folders. The lookup
`0x5c1c65(out, list, type, name, flag)` takes the first folder of the list
that holds the name (`0x5c1ec8` joins folder and name, `0x5c22f0` asks the
file manager, `0x5b94ae` → `0x5b96c8` normalises, `0x5b9cfd` looks it up).

**The texture path** (built at `0x414633..0x415056` inside `0x413ccc`,
stored by `0x5cb046`, read by `0x5cb03f`, used by `0x5c9a3c`):

1. `ExpansionShared` `Accessories`, `Skins`, `SkinsBuy`, then
   `TemplateNPCs`.
2. Packs 7, 6, 5, Deluxe, 4, 3 and 2, each `Accessories` then `Skins`.
3. `ExpansionPack/ExpansionPackAssets`.
4. `GameData/` `Skins`, `Textures2`, `Textures` (prefix `0x415336(0)`; the
   0 is the `esi` compared at `0x4145e2`).
5. The download folders, from `0x43bdc5`.

**The registry path** (`0x5835ed`, called from `0x587c3c`, list at
`0x6f6bc0`):

1. `GameData/` `Skins`, `cmx`, `cmx2`..`cmx10`, `cmxpreview`, `People1`,
   `People2`, `Accessories1`, `Accessories2`, each only if it exists
   (`0x5b9b92`).
2. `ExpansionShared` `Skins`, `SkinsBuy`, `Animations`, `Skeletons`, then
   `TemplateNPCs`, then `ExpansionShared/Accessories`.
3. Packs 7, 6, 5, Deluxe, 4, 3 and 2, each `Skins`, `Animations`,
   `Accessories`.
4. `ExpansionPack/`, `ExpansionPack/ExpansionPackAssets/`.
5. The download folders without an `.ndx`, in reverse
   (`0x58413b..0x5842b4`).

`0x59f844` globs the list once (`0x5c1a7d`, folder by folder through
`0x5c1ab3` and `0x5c1af4`) for one file group (`0x6f76ac`) whose
extensions are both `.cmx` and `.bcf` (`0x59e139..0x59e15b`). So each
folder gives its text and binary catalogs together, and no kind comes
first across folders. The glob (`0x5c11d6`) keeps one entry per key, from
the first folder. The key (`0x5c1774`) is the counted lowercase
file-name buffer, extension included (`0x5c17a3` only puts a NUL at the
dot), plus the number from a `_<n>_` prefix. `0x59f087` registers
each file's skeletons (`0x59f18c`, map `0x5a25a3`), suits (map `+0x28`)
and clips (`0x59f34c`). A name already registered by a file keeps its
first entry: the new one is released (`0x598d8a`, `0x5954a5`). Only a
placeholder (entry `+0x2c` clear) is replaced (`0x5a2207`, `0x5a23a8`).
A suit keeps the list it was read from (`+0x10`, `0x59f283`) and so does
a clip (`+0x58`, `0x59f423`).

**The index path** (`0x6f6bbc`): `GameData/Animation` and the download
folders with an `.ndx`. `0x5a0212` → `0x59fc48` reads each index after the
registry's pass, and inserts only names not yet held (`0x59fd07`,
`0x59fe4e`). So an expansion's clip wins over the same name in
`GameData/Animation`.

A suit's mesh is looked up on the suit's list (`0x59e32a`: the BMF type
when the file manager's `+0x2c` flag is set, else SKN). A clip's samples
are looked up on the clip's list (`0x5972a2`: type `cfp`, then `bin`).

**Port.** `Assets` now sorts each name's sources by its path
(`Search::Skins`, `Search::Textures`; `Search::Index` for a clip read
from `GameData/Animation`). `find`, `read` and `sources` follow that
order, and `find_in` and `read_in` take a path. `sims-people`'s
`appearance.rs` orders catalogs by `Search::Skins`, both kinds together
in each folder. Before this pass it took every text catalog before any
binary one, so a suit in a base `Skins` binary catalog lost to the same
suit in an expansion's text catalog. `animation.rs` `animation.rs`
reads the `.bcf` files of the registry's path (one per name, first
folder), then the index's, keeping the first clip of each name. Each clip
remembers its path and reads its `.cfp` on it.

The Complete Collection has 47 names held by several folders with
different bytes: 11 `.bcf`, 19 `.cfp`, 4 `.bmf`, 2 `.skn` and 11 `.bmp`.
The five suits whose meshes conflict are all registered from the registry
path's own catalogs, so the registry order decides their meshes exactly.

**Tests:**

- `assets.rs`: `a_texture_is_found_on_the_texture_path_in_its_order`,
  `a_person_file_is_found_on_the_registry_path_in_its_order` (including
  `find_in(…, Search::Index)`) and
  `a_folder_off_both_paths_comes_last_in_scan_order`.
- `appearance.rs`: `catalogs_load_by_folder_both_kinds_together`.
- `animation.rs` (`sims-people`): `an_unreadable_later_copy_is_skipped`.

## Decision 2: semi-globals (Verified)

An object file's `GLOB` chunk names its semi-global file. `0x43bb65..0x43bc68`
appends that name to the manager's folder `+0x34`. `0x43af03` sets that
folder to `0x415336(0x18)`, `GameData/Global/`, and `0x43af34` mounts it.
The path is lowercased (`0x5b8a01`) and opened (`0x43e44b`: the cache
`0x411bbf`, else `0x4565af` and `0x465949`). The original searches
nowhere else.

The port takes the first file of that name in load order. The index
mounts `GameData/Global` first, so it picks the same file whenever
`GameData/Global` has it (unless a subfolder of `GameData/Global` holds
the name too and is indexed first); in the Complete Collection all 24 semi-global
files are in `GameData/Global/Global.far`, each once. Where
`GameData/Global` lacks the name, the port keeps looking in later folders
while the original finds nothing; that is left as it is, since it only
adds objects the original cannot load.

**Test:** `a_semi_global_is_read_from_the_global_folder_before_any_other`
(`tests/integration/catalog.rs`): the same file name in
`GameData/Global/Global.far`, `GameData/Objects` and `Downloads` resolves
to the first.

## Decision 3: Make New Character lists and clip conflicts

**3a. Textures (Verified).** `0x40895a` globs the texture path's `.bmp`
files and then its `.tga` files into one list (`0x5c1155`, `0x5c188c`,
`0x5c1a7d`). The list keeps the first folder's entry of each name
(`0x5c11d6`). Its entries (`0x5c1695`) hold the lowercase name, cut at
the extension's dot by a NUL (`0x5c17a3`), and the number from a
`_<n>_` prefix. The comparison `0x5c1774` compares the names with
`0x431726`, which compares the whole buffer (length, then `memcmp`), so
the extension still counts, plus the number. A `.bmp` and a `.tga` of
one name are both listed, as `Assets` lists them. The old doc said the
original "may list it twice" for a file two folders hold; it lists it
once, as `Assets` does. No code changes.

**3b. Suits (Verified).** `0x409255` walks the registry's suit map
(`[0x41570c()+0x28]`, first entry `0x5807c2`) and skips keys starting with
"suit-" (`0x6c0f84`), as the port does.

**3c. Clips and samples (Fixed).** `Animations` used to rank only the 29
expansion folders and refuse any conflict involving `GameData/Animation`
or `Downloads`. It now ranks every folder by `Search::Skins`:

1. the registry path's folders;
2. `Downloads`;
3. `GameData/Animation`.

A folder on neither path is still refused, and so are two definitions at
one rank (one folder, or two `Downloads` folders, whose order is the file
system's). `samples()` used to refuse whenever two sample files differed.
It now takes the one earliest by the same rank (`0x5972a2` → `0x5c1c65`),
and refuses only a tie or an unranked file. In the Complete Collection
this settles the 19 `.cfp` conflicts (each between pack 3 and
`ExpansionShared`, where the shared folder wins) and the one `.bcf`
conflict between pack 6 and `Downloads` (pack 6 wins).

**Tests** (`animations.rs`):

- `the_registry_path_wins_over_downloads_and_the_animation_index`
- `differing_sample_files_are_read_from_the_first_on_the_path`
- `differing_definitions_off_the_checked_path_are_refused`, which no
  longer expects a refusal between pack 7 and `GameData/Animation`.
- `identical_sample_files_keep_the_location_read_first`

Identical sample files keep the location ranked first, so a lower-ranked
identical copy cannot hide a better-ranked one. In `sims-people`, a later
copy of a `.bcf` name that cannot be read is skipped; only the first
copy's read error stops the scan, as before. `Animations::samples` keeps
only the best decoded sample file while it looks, not every candidate.

### Follow-ups for Decisions 1 and 3

- `Downloads` is one rank here. The original reads a download folder
  without an `.ndx` on the registry path, and one with an `.ndx` on the
  index path after `GameData/Animation`; `Assets` does not tell the two
  apart.
- A clip or suit the index pass reads looks its samples and meshes up on
  the index path. `sims-people` does this for clips from
  `GameData/Animation`, but meshes always use the registry order, and
  `sims-content`'s `Animations` ranks every sample file by the registry
  order.
- `Animations` reads the clips the object index holds, not the registry
  path's folders. A loose clip in `GameData/Skins` is not seen, and a
  file name two registry folders hold is read from both. In the Complete
  Collection, both copies of each of the 11 `.bcf` names held twice give
  the same clip names, so reading both adds no clip there.
- A real folder named like an archive (`x.far/`) is taken as an archive
  boundary when ranking.

None of these changes what the Complete Collection loads.

## Decision 4: a person's room light

**Verified.** The lot renderer's object draw `0x4ab56d` sets every drawn
object's lighting record, a person's included. The cast to a person
(`0x4ab605`, to the person class) only lets a person on the level above the top
one be drawn.

1. The fine position is `+0xf4`/`+0xf8` and the level `+0xfe`.
2. `0x467482` reads the light byte of that tile, times 1/255
   (`0x667664`).
3. The setter `0x4b4525` holds the value between 0.5 (`0x6c7420`) and the
   time of day's brightest (`0x6c741c`, 1 by day and 0.8 otherwise).
   This happens at `0x4ab662..0x4ab66e`.
4. Draw slot `0x20` follows.
5. The person's draw reads the record back (`0x4b4499` at `0x590ddb`) and
   draws at full light when the person is under the pointer (`+0x114`
   bit 0, `0x590de6`).

The port already did all of this for a whole tile.

**Fixed: split tiles.** When the tile's room word is −5 (a diagonal wall
splits it), `0x467482` does not use the tile byte.

1. It finds the triangle the position is in (`0x4671f8`, comparing the
   fine position's fraction of a tile, `0x667278` = 1/16).
2. It returns that triangle's room light unrounded
   (`0x467642..0x46767f`): 0.8 (`0x667638`) for a pool, the larger of the
   light and 0.8 for an occupied unlit room, otherwise the light (room
   `+0x6c`). This is `Room::shown_light`, which
   `sims_render::lot::room_fraction` reads.
3. With no room it returns full light (`0x666748`).

The port used `World::room_at`, which takes a neighbouring tile's room
for a split tile. `sims_people::lot::level` now takes the triangle the
way `sims_render::lot::Lot::room_at` does for objects, and its room's
fraction. A point exactly on the diagonal is in triangle 1 or 4: the
original takes the other only when the point is strictly past it (`ja`
at `0x4675f1` and `0x46762c`). `Lot::room_at` uses strict comparisons on
both sides and falls back to the first half on the diagonal; that is a
follow-up in `sims-render`, which this pass does not touch.

The triangle is taken in the view's frame, so it depends on the camera's
rotation. The draw turns the fine position with the camera before the
call (`0x47bc1f` at `0x4ab652`, about 1023: at rotation 1 (x, y) becomes
(1023 − y, x), at 2 (1023 − x, 1023 − y), at 3 (y, 1023 − x), with the
original's first word our y). `0x467482` turns the tile back
(`0x434f58`, by `(−rotation) & 3`) but turns each triangle forward, to
`((t − rotation − 1) & 3) + 1` (`0x467586..0x4675a8`), and tests the
turned fraction. A point `f` sixteenths into a tile is `15 − f` into it
when turned half round, so a point on or one sixteenth off the diagonal
can fall in another triangle at another rotation. A whole tile's light
does not change. The first half is taken when its turned triangle is the
one wanted or none, otherwise the second (`0x467636..0x467642`).
`level` takes the camera's rotation. Every other object's lighting
record comes from the same call, so `sims_render::lot::Lot::room_at`'s
triangle for objects should turn with the camera too; that is part of
the `sims-render` follow-up. The 28 ratchet scenes are unchanged.

**Test** (`lot/tests/lighting.rs`):
`a_person_on_a_split_tile_takes_their_triangles_light`, at all four
rotations and on both diagonals.

## Decision 5: camera and depth

**5a. Camera (Verified).** The house camera `0x49b0de` builds its matrix
from two turns made by `0x5c3a20` (x87 `fsin`/`fcos`):

- (45 − 90 × rotation) degrees about the vertical (45 at `0x667430`, 90
  at `0x6682f0`, π/180 at `0x66742c`, π at `0x673438`);
- π × −1/6 about the horizontal (`0x6682ec`).

The eye is 12.5 (`0x6682f4`) short of the far plane, whose sum uses 68
(`0x668310`), as `View::eye` already places it. `raster::Camera::house_view` has the same
angles, built from square roots, so a sine or cosine may differ in its
last bit. On the lot, people are placed through the lot renderer's
projection (`View::screen`), not through `Camera`, which only the
offscreen tests use.

**5b. Depth (Follow-up).** People are drawn with the lot's own depth
space (`sims_render::depth::Depth::point`) interpolated across each
triangle. The original rasterizes the mesh through Direct3D with the
matrix above, against a depth buffer the lot's sprites filled. Comparing
the two needs the projection's depth range and how the sprite depths are
written into that buffer. That is not done
here. `Depth::point` and the 28 ratchet scenes are left as they are, and
the docs (`sims-people/src/lot.rs`) keep it marked unverified.
