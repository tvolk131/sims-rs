# Content and people 1.91 follow-ups

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-content/src/{assets.rs, animations.rs}`
  - `crates/sims-content/tests/integration/cc_resilience.rs`
  - `crates/sims-people/src/{animation.rs, appearance.rs, bob.rs, lot.rs, lot/drawing.rs, lot/parts.rs}`

This closes the follow-ups that "Content and people 1.91 parity" (#685)
left open for Decisions 1, 3 and 5b. Each item is marked **Fixed**
(ported here, with tests), **Verified** (the port already matched; the
docs now give the addresses) or **Residual** (left open, with the
reason).

All addresses are Complete Collection 1.91, read from
`cache/harness-runtime/sims-image-00400000.bin`. No game names or
strings are quoted. `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION`
stays 12. `crates/sims-game/tests/ratchet.txt` is unchanged, and every
ratchet scene is byte-identical.

## Summary

| Item | Status |
| --- | --- |
| 1. Download folders with and without an index | **Fixed** |
| 2. Samples of a clip the index read: on the index path | **Fixed** |
| 3. Meshes of a suit the index read: on the index path | **Fixed** |
| 4. `Animations` reads the registry folders, each name once | **Fixed** |
| 5. A real folder named like an archive | **Fixed** |
| 6. A person's mesh depth against the lot's depth buffer | **Fixed** above level 1; level 1 **Verified** |

## The two paths

0x584166..0x5842b4 sorts the download folders. 0x43bdc5 lists them: the
distinct folders, trailing separator kept, of the object files whose
flags (+0xb4 & 0xc) are 8, in object order. For each folder, from last to
first:

1. Strip the trailing separator.
2. Split the folder with 0x41200b. This takes the name after the last
   separator, up to the last `.` after it, and drops the extension.
3. Test for `<folder>\<name>.ndx` with 0x5b9b92.
4. A folder without that file goes onto the registry path (0x6f6bc0).
   A folder with it is removed from the registry list (0x5871ff).

0x5843cb..0x584468 builds the index path (0x6f6bbc): `GameData\Animation`
if it exists, then the indexed download folders in forward order.

- The registry is read on the registry path (0x59f844, at 0x5843b6).
- The index pass 0x5a0212 is then given the index path (at 0x584562;
  reloaded at 0x587194 / 0x5871a5).
  - It globs the index group (`.ndx`) over that path and keeps the first
    file of each name.
  - It reads each file with 0x59fc48: three sections (skeletons, suits,
    clips), each of (name, file) pairs, with `.bcf` appended to the file.
  - Each entry becomes a placeholder (0x5a2185, 0x5a2326, 0x5a24c7) that
    records the index path. It is added only when the registry has no
    entry of that name (0x59fd07, 0x59fe4e).

## Decision 1: download folders and their index (Fixed)

`Assets` now notes a download folder that holds an index named after the
folder itself. `assets::names_index` matches the original's split, so
`Downloads/Pets.far/` is indexed by `Pets.ndx`. A file or an archive
member of that name counts.

`Search::rank_indexed` ranks the folders:

- Registry path (`Search::Skins`): `SKIN_FOLDERS`, then the download
  folders without an index, then `GameData/Animation`, then the indexed
  download folders, then anything else.
- Index path (`Search::Index`): `GameData/Animation` (0), then the
  indexed download folders (1), then a lenient fallback in registry
  order. The original finds nothing there.

`Assets::rank` and `Assets::path_of` apply the folder's own index.
`Search::rank(folder)` keeps the unindexed answer.

Approximations, left as residuals:

- Every download folder shares one place. The original orders them by
  object order, reversed on the registry path.
- A download folder is classified by its files alone. The original lists
  only folders that hold a downloaded object (0x43bdc5), so a folder with
  an index and no such object is on neither path there.
  `ImportWardrobe` and `AvatarRegistry` (`mount_avatar_paths`) already
  classify download folders by object; `Assets` does not. Sharing that
  needs an `Install` and the objects' scan inside `Assets::scan`.
- An index can name a catalog in a folder under its own. The simulation
  loads such a suit on the index path. A live slot carries only the
  catalog's location, so `sims-people` takes the path from that folder,
  which is unindexed. Carrying the provenance would change
  `sims_sim::BoundSlot`, which is out of scope here.

## Decision 2: a clip's samples (Fixed)

0x5972a2 looks up a clip's samples only on the path the clip recorded
(+0x58): the `cfp` group, then `bin`, through 0x5c1c65, with no fallback.

- `sims-people` already did this for `GameData/Animation`.
  `Library::load_order` now takes each file's path from
  `Assets::path_of`, so a clip from an indexed download folder also looks
  its samples up on the index path.
- `sims-content`'s `Animations` used to rank every sample file in
  registry order. It now keeps every location of each sample file. It
  ranks them on the path of the clip's definition
  (`Animations::clip_path`): the index path when the best-ranked
  location of that definition is past the registry's folders.
  Decoded samples are cached per skill, sample counts and path, so a
  registry clip and an index clip of one skill keep their own samples
  whichever is asked for first.

## Decision 3: a suit's meshes (Fixed)

The mesh loader 0x59e32a takes a path and calls 0x5c1c65 for the mesh
groups on it: the binary group (`.bmf`, 0x6f76b0) when the flag
[0x5b8f64()+0x2c] is set, then the text group (`.skn`, 0x6f76b4). Both
of its callers pass the appearance's own path (+0x10):

- 0x59e1b6, the hook at 0x6f7638 that 0x595629 calls for each binding;
- 0x59e59b, for each binding not yet loaded.

The two path globals reach the avatar registry only through 0x59f844
(the registry path) and 0x5a0212 (the index path). So a suit read
through an index looks its meshes up on the index path.

`appearance::load_appearance_on_path` and
`load_appearance_live_on_path` return the path of the suit's catalog
(`Assets::path_of` of its folder). `appearance::load_mesh_in` reads the
mesh on that path: a `.bmf` in a folder the path holds
(`Assets::find_on_path`, `Search::holds`), then a `.skn` there, and only
then either from the lenient fallback after the path, where the original
finds nothing. `Body::load`, `Body::load_lenient_*`, the censor
boxes and `Bob::load_suit` use them. `load_mesh` keeps the registry
order. The appearance load order ranks folders with `Assets::rank`, so
an indexed download folder's catalogs come after `GameData/Animation`'s.

## Decision 4: `Animations` reads the registry's folders (Fixed)

`Animations::load` now scans the base game's person folders on the
registry path as well (the `GameData` entries of `SKIN_FOLDERS`, which no
object mount holds). A loose clip in `GameData/Skins` is now seen. Only
the folder itself is listed, not the folders under it, so an unreadable
folder under it does not fail the load. The registry lists each path
entry's folder (0x5c1a7d through 0x5c1ab3), and `Assets` ranks a folder
under one as off both paths.

A `.bcf` file name that several registry folders hold is read from the
first only (0x5c11d6). Download folders share a rank (Decision 1), so of
two files that share a name, the first in the walk `Assets` lists them
in is read: each directory's entries in upper-cased name order, depth
first, so `Downloads/Zed` comes before `Downloads/_Alt`. Exactly one file
is read, even when two archives of one folder hold the name. That is the
file `Assets` finds and `sims-people`'s library takes. Index-path
folders read every file they hold, as before; `GameData/Animation` is
read only through its archives, so a loose `.bcf` there is still
skipped.
CC's one index (`Animation.ndx` in `Animation.far`) lists exactly the
archive's 1194 `.bcf` files: 2 skeleton, 286 suit and 1744 clip entries
over 2 + 286 + 906 distinct files.

## Decision 5: real folders named like archives (Fixed)

A sample or clip's folder now comes from its `Resource`
(`assets::folder`) rather than from parsing its location string. A real
folder `Downloads/x.far/` is therefore a folder, not an archive
boundary.

## Decision 6: a person's depth against the lot's depth buffer

1.91 draws people through Direct3D into the lot's own 16-bit depth
surface.

- **Shared surface.** The software lot pass writes it through the lock
  at 0x4b017b (colour [0x6f0c1c], depth [0x6f0c20], pitch [0x6f0c24]).
  0x5df919 attaches the Z buffer and 0x5dfc2d stores it at
  [surface+0x5c].
- **Frame order** (0x4a9262): static lot pass, unlock 0x4b027d, people
  pass (0x5ce76a), then the moving-sprite pass under a fresh lock. The
  people pass never clears depth.
- **States** (0x5ce959..0x5ce977): ZENABLE (from [state+0xa8], 1 by
  default at 0x49b07a) and ZFUNC LESSEQUAL. ZWRITEENABLE is 1 for opaque
  materials (0x5d3ac6) and 0 for alpha-blended ones (0x5d3aa1).
- **Viewport** (0x5ce2ae, 0x5cf206): a version-1 viewport with a depth
  range of 0 to 1.
- **Projection** (0x49b8c4): orthographic, near 0 (0x49b506), far
  347.2285 (0x49b124..0x49b187, the port's `SCALE`). The eye is 12.5
  short of far (0x6682f4), and the software screen matrix's m33 is 65535
  (0x49b56d).

So a vertex's depth is 65535 × z_view / far. With w constant, linear
interpolation is exact.

- **Level 1: Verified.** `Depth::point` (ground rows, then a linear
  height term of 0.5 depth per near-zoom pixel) is exactly that value.
- **Above level 1: Fixed.** The original moves the model by its level's
  offset (0x5922d2..0x592394) and projects it, so the floor height goes
  through the same linear height term. The port instead took the floor
  height off and added the lot's per-level depth (−967). Per floor that
  was −115.6 − 39.8 − 967 = −1122.4, against the original's
  −115.6 − 877.6 = −993.2, so people upstairs were about 129 units too
  near. `lot::person_depth` is `Depth::point` on level 1 with the floor
  heights put back into the elevation. All three lot draws and the
  far-to-near order use it.
- **Residual: does an opaque person write depth?** Opaque materials have
  ZWRITEENABLE = 1, but the depth-buffer dump `Depth::point`'s doc cites
  shows no people in it. The port keeps people out of the lot's depth, as before.
- **Residual: `Depth::point`'s doc** in `sims-render` still calls the
  people's depth unverified. `sims-render` is out of this PR's scope, so
  the verified wording is here and in `sims-people/src/lot.rs`.
- **Residual: rounding.** The driver's own conversion to 16 bits is
  outside the executable. The port's truncating `as i32 <=` test differs
  from it by less than one unit.

**Ratchet.** All 28 scenes with a `level` line are on level 1, and none
has a Sim upstairs. With the fix, every scene's `ratchet:` line is
byte-identical to main's. The 08:16 `people` scores do not move:
far-r0-cut-0816 0.77%, far-r1-cut-0816 10.00%, medium-r1-cut-0816 9.92%,
and none for near-r3-down-0816 or near-r0-up-0816. The depth change does
not explain those low scores.

## Complete Collection check

A temporary probe, not committed, dumped the results for the CC install
on main and on this branch:

- `Animations`: every clip name's clip and samples;
- `Library`: every clip's samples;
- every appearance's binding meshes.

Both dumps are identical: 7950 `Animations` clips and their samples,
7950 `Library` clips with their samples, and 3413 suit meshes. Each run
also has the same 36 errors. CC has no download folders, and its one
index names only the `.bcf` files of `Animation.far`, so none of these
fixes changes what it loads. The strict Goth and Scenario hashes stay
bit-exact.

## Tests

- `sims-content` unit tests:
  - `a_download_folder_with_its_own_index_is_on_the_index_path`
    (ranks, `path_of`, archive-member indexes, `names_index` with
    extensions);
  - the updated `a_person_file_is_found_on_the_registry_path_in_its_order`.
- `sims-content` integration tests (`cc_resilience`):
  - `a_download_folder_with_its_own_index_reads_after_the_animation_archive`
    (indexed vs unindexed downloads, and real `.far` folders with and
    without an index);
  - `an_index_read_clip_takes_its_samples_from_the_index_path`;
  - `a_registry_file_name_is_read_from_its_first_folder_only`
    (`GameData/Skins` is enumerated);
  - `a_registry_clip_and_an_index_clip_of_one_skill_keep_their_own_samples`
    (both orders);
  - `download_folders_sharing_a_file_name_read_it_from_the_first`;
  - `download_folders_sharing_a_file_name_read_it_in_the_walk_order`;
  - `archives_of_one_folder_sharing_a_file_name_read_it_from_the_first`;
  - `a_folder_under_a_base_person_folder_is_not_read`;
  - `an_unreadable_folder_under_a_base_person_folder_is_not_listed`.
- `sims-people` unit tests:
  - `an_indexed_download_folder_is_read_on_the_index_path` (clip order
    and sample path);
  - `a_suit_takes_its_meshes_from_the_path_it_was_read_on` (registry,
    index and live catalogs, through `Body::load`; a `.skn` on the path
    before a `.bmf` off it);
  - `an_indexed_download_folders_catalogs_load_after_the_animation_archives`;
  - `a_person_upstairs_is_as_deep_as_their_moved_model` (levels 1 to 5,
    every zoom and rotation).
