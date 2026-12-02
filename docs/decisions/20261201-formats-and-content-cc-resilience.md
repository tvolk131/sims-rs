# Formats & Custom Content Resilience Pass

## Context

`sims-formats` and `sims-content` parse untrusted binary and text files from user-managed directories (`Downloads/`, `GameData/UserObjects/`, `GameData/Skins/`, `GameData/Floors/`, `GameData/Walls/`, `UIGraphics/`). An audit of every parser and content loader uncovered:

1. **Upfront OOM amplification on truncated or malformed headers/payloads (`sims-formats`):**
   - `bitmap::bmp` allocated `vec![0u8; w * h * 3]` (up to 48 MiB) before validating `(depth, compression)`, uncompressed pixel body size, or RLE8 compressed stream commands.
   - `sprite::Frame::decode` (`SPR2`) and `legacy_sprite::decode_frame` (`SPR#`) allocated up to 80 MiB / 64 MiB before validating compressed row/pixel commands.
   - `lot::Array::parse` allocated up to 64 MiB (`Vec::with_capacity(len)`) before validating `encoding` or minimum RLE byte count.
   - `animation::read_cfp` allocated up to 28+ MiB (`translations`, `rotations`, and per-axis buffers) before validating the CFP opcode stream.
   - `iff::Iff::scan_types_from_reader` allocated the entire `rsmp` payload (up to 128 MiB) before checking its 20-byte signature/header or streaming its entries.
   - `career::Career::parse` (`CARR`), `behavior::InteractionTable::parse` (`TTAB`), `sprite::DrawGroup::parse` (`DGRP`), and `strings::StringTable::parse` (`STR#`) used loose entry-count bounds or uncapped `Vec::with_capacity` before reading records.
2. **Panic and integer-overflow hazards (`sims-formats`):**
   - `sprite::Preview::channel` divided by `self.width` (panicking on `width == 0` with non-empty `rgba`) and indexed `self.depth[i]` without bounds checking.
   - `lot::Array::cell`, `neighborhood_file::map_padding`, `field::Fields::string`, `iff::Iff::scan_types_from_reader`, and `legacy_sprite::decode_frame` had unchecked arithmetic on untrusted or synthetic offsets/dimensions.
   - `neighborhood_file::map_padding` did not verify `offset >= 64` or the `rsmp` tag before slicing `offset + 4..offset + 8`.
3. **Early custom-content OBJD version gap (`sims-formats`):**
   - `Sims.exe` 1.91 (`0x431759`) upgrades both OBJD version `136` (`0x88`) and version `137` (`0x89`) to `138` (`0x8a`). `ObjectDefinition::parse` accepted `136` and `138..=142` but rejected `137`.
4. **Custom-content startup failures & non-regular-file hazards (`sims-content`):**
   - `ArchivePool::read_range` allocated `vec![0u8; size as usize]` without checking `size <= far::MAX_MEMBER` or `offset + size <= file_len`.
   - `Resource::read`, `Resource::read_head_with`, `ArchivePool` (`OpenArchive::open`), `UiGraphics`, and `Neighborhood` (`open_with_file`, `read_iff`) opened loose files/archives via `File::open` / `std::fs::read` instead of `open_regular_nonblocking`, and `Neighborhood::patches` returned non-regular files (allowing a FIFO in `Downloads/`, `Neighborhood.iff`, or `Patch/` to block reads).
   - `import_wardrobe::download_providers` aborted `AvatarRegistry::load` and `ImportWardrobe::load_lenient` on any malformed `.iff`, bad `rsmp`, or short `OBJD` in `Downloads/`, even though `Catalog::build` and native `0x43b89c` (`0x43b963`/`0x43b972`) skip unreadable `.iff` files, and lost non-UTF-8 mounted directory identity by round-tripping through lossy strings.
   - `import_wardrobe::resources_with_dir` rejected filenames starting with `_` without a second `_` within 11 bytes (`0x5c17a3`, where native had a stack buffer overflow) even in lenient startup paths, and stripped non-numeric `_word_` prefixes to ID 0, colliding unrelated custom skins/textures.
   - `index::ntfs_entries` and `index::mount_key` rejected any non-Windows-1252 Unicode filename anywhere under mounted directories during lenient startup.
   - `Assets::scan`, `SurfaceCatalog` / `Surfaces`, `Animations::load_with_pool`, and eager `AvatarRegistry::load_with_pool` reads aborted instead of skipping corrupt custom-content files/archives with diagnostics; a corrupt `.flr`/`.wll` resource map could still consume surface IDs via physical fallback; a corrupt same-name `.cfp` could disable a valid clip's samples; and unreadable eager `.cmx`/`.bcf`/`.ndx` files could poison `first_skeleton_error` and disable valid BCF skeletons.
   - `install::resolve`, `UiGraphics::resolve_cached`, `Assets::scan`, `Animations::load_with_pool`, and `Neighborhood::{patches, houses, zoning_rows}` could error with `NotADirectory` when a stray regular file collided with a directory name (while still needing to propagate genuine I/O errors such as `PermissionDenied`); `UiGraphics::read_directory` did not filter compressed FAR members or pre-check directory length.

## Decision

- **Validate before allocating across `sims-formats`:** Perform zero-allocation dry-run validation of compressed BMP RLE8, SPR2, SPR#, and CFP streams before allocating full pixel/sample buffers, validate and stream large `rsmp` chunks in `Iff::scan_types_from_reader` through the sliding window with an explicit `MAX_RSMP_TYPES = 65_536` cap shared with slice `Iff::parse` / `ResourceMap::parse` (and exact header error-offset parity), tighten record-size lower bounds (`DGRP` v20000..=20004, `CARR`, `TTAB`, `STR#`), and eliminate the `Preview::channel` divide-by-zero / depth-OOB panics and unchecked offset arithmetic.
- **Accept OBJD version `137` (`0x89`):** Match `Sims.exe` 1.91 `0x431759` by allowing `136..=142` in `ObjectDefinition::parse`.
- **Keep strict vs. lenient startup boundaries clean in `sims-content`:**
  - Preserve strict native validation in `ImportWardrobe::load` (`strict = true`) and `GameData/Animation/*.far` (`all_far_members`), keeping 100% bit-exact behavior on all shipped Complete Collection assets and wire formats (`Saved::FORMAT == 18`, `PROTOCOL_VERSION == 12`, `InlineWords`).
  - In lenient startup loaders (`AvatarRegistry::load`, `ImportWardrobe::load_lenient`, `Assets::scan`, `Surfaces::build_with_diagnostics` / `SurfaceCatalog::build_with_diagnostics`, `Animations::load_with_pool`), skip corrupt/unreadable custom-content `.iff`, `.far`, `.flr`, `.wll`, `.bcf`, `.cfp`, `.cmx`, and `.ndx` files cleanly with explicit diagnostics (`AvatarRegistry::diagnostics()`, `ImportWardrobe::load_lenient` error map, `Assets::diagnostics()`, `Animations::diagnostics()`, `Surfaces::build_with_diagnostics()`).
  - Separate read failures on eager `.cmx`/`.bcf`/`.ndx` from genuine decode failures so unreadable custom files never poison `first_skeleton_error` and disable valid BCF skeletons.
  - Validate `.cfp` candidates per clip sample counts in `Animations::samples` so a corrupt custom `.cfp` does not disable a valid same-name sample file while preserving ambiguity errors between two valid differing files; reject corrupt surface `rsmp` maps before reserving floor/wall IDs.
  - Carry exact mounted directory keys (`MountedDir`) through `download_providers` so non-UTF-8 download directories preserve sibling suit/texture discovery; in lenient `resources_with_dir`, only strip numeric `_<id>_` prefixes so ordinary `_word_` custom textures keep their full stem.
  - Use fallible `is_directory` / `is_regular_file` metadata helpers to handle missing paths and file-vs-directory collisions without swallowing `PermissionDenied` or other real I/O errors; route loose-file, archive, and `Neighborhood` reads through `open_regular_nonblocking` with bounded range checks in `ArchivePool::read_range`, and filter non-regular entries out of `Neighborhood::patches` (so downstream callers such as `sims-vm/src/neighborhood_open.rs` never receive FIFOs without modifying crates outside this pass's boundary).

## Consequences

- Zero changes to any shipped Complete Collection parse result, saved format, network protocol, or simulation hash.
- Malformed or hostile inputs in `sims-formats` fail fast without panics or multi-megabyte upfront OOM allocations.
- Real-world custom content (corrupt downloads, early OBJD v137 items, mixed-case extensions, Unicode folder/file names, underscore-prefixed textures/meshes, and non-regular files) no longer crashes boot or catalog loading.
- Strict-mode tests (`ImportWardrobe::load`, `GameData/Animation` compressed-member checks) remain untouched.
