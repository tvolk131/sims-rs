# The resampler's shared slot spacing, the portrait-stub atlas, and the 34-address rescan

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-render/src/assets/{preview.rs, tests.rs}`
  - `crates/sims-people/src/{caf_preview.rs, appearance.rs, rig.rs}`
  - `crates/sims-content/src/{catalog.rs, surfaces.rs, assets.rs}` and
    `crates/sims-content/tests/integration/catalog.rs`
  - `crates/sims-vm/src/lifecycle/store.rs` (the character splice)
  - this ADR
- **Closes:** [`docs/legacy-mining-audit.md`](../legacy-mining-audit.md)
  §3 `sims-content` items 14 and 15, and its 34-address rescan list. Each
  is ported here or recorded below with its owner.
- **Also closes** two follow-ups of #764
  ([ADR](20261203-sims-formats-rsmp-labels-stored-indices-bones-objt.md)):
  - floor categories read `Iff::resource_label_bytes`;
  - `rig.rs`'s "one root" doc.
- **Also closes** #748's
  ([ADR](20261203-sims-content-resource-key-and-anim-clips.md)) residual
  "`0x43ba52` checks OBJD `+0x20`".

`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` 12 and `ALBUM_FORMAT` 2. The
ratchet's 28 scenes are byte-identical and
`crates/sims-game/tests/ratchet.txt` is unchanged. The one public
addition is `sims_content::Catalog::passes_over`.

All addresses are Complete Collection 1.91, read from
`cache/harness-runtime/sims-image-00400000.bin` (base 0x400000). This is
disassembly only, with no new live capture.

## 1. Item 14: one slot spacing for both axes (`0x4ba79c`)

### The rule

- `0x4ba79c` builds one table of taps for each axis. A tap is
  `{source index, weight}`, 8 bytes. Output pixel `i`'s taps start at slot
  `i * spacing` of one buffer (`0x4bab10`).
- The spacing (`[ebp-0x2c]`, `0x4baa6a..0x4baa7b`) is
  `trunc(2 * width_x + 1)`.
  - `width_x` is the horizontal filter's width: `1 / x_scale` stored as a
    single-precision float when shrinking, else 1.
  - `x_scale = out_w / (f32)w`, also single precision.
- The vertical table (`0x4bafa6..0x4bafc4`) reuses that same spacing and
  buffer (`0x4baad4`).
- Rows are built and normalized in order. So a vertical row that needs
  more taps than `spacing` spills into the next row's slots. The next row
  then overwrites that tail, after the first row was normalized, and the
  spilling row reads the next row's first taps as its own last ones.
- The horizontal table does not spill at any size the callers pass: its
  count is about `floor(2 * width_x) + 1`. The bounds round the centre
  differently on each side (below), so a much larger surface could exceed
  that by one.
- Each row is normalized when it is built (`0x4bb0d9..0x4bb0eb`), before
  the next row is written. The overwritten slots are read as they are,
  not normalized again. The pixel pass then divides by the weight its
  taps sum to (`0x4bb25e..0x4bb261`, `0x4bb322..0x4bb343`), which is no
  longer 1 for a spilled row.

A row has about `floor(2 * width_y) + 1` taps. So spilling needs
`floor(2 * width_y) > floor(2 * width_x)`: the vertical filter must be
wider by enough to cross an integer.

A row's bounds are the ceiling of the unrounded centre minus the width and
the floor of the centre stored as a single-precision float plus the width
(`0x4bafce..0x4bb009`), with the width a single-precision float
(`0x4baf76`).

The spill is visible when a replaced tap differs from the one it replaces,
in source or weight. A zero tap can be replaced by a nonzero one, and a
nonzero by a zero. A tap at distance exactly `width` from its centre has
filter value 0.

### Reachability, caller by caller

| Caller (1.91) | Live port | Reaches a visible spill? | Disposition |
| --- | --- | --- | --- |
| Neighborhood `BMP_` 512/513 at 0.5 when 1024 is absent (`0x4ba778`) | `sims-render` `neighborhood/surface.rs` `resample_half_565` | **No**, for any image 2 or more wide (proof and census below) | No change |
| Speech picture (`0x4e5cff`, cell 16 or 32) and rendered thumbnail (`0x4e57a6`, cell 37) through `0x4e5aee` | `sims-render` `assets/preview.rs` `resample` (`shrink_into_cell`) | Yes, when `fit` clips the squared rect to a non-square near the 200×200 surface's edge (census below) | **Ported** |
| Portraits `BMP_` 2002–2007 (`0x4e7b24` onward) | `sims-people` `caf_preview.rs` `hermite_resample` | Fixed crops are square to their target. An auto crop (2005/2006) can come out non-square only when it saturates at the canvas edge | **Ported** |
| Live Create-a-Family turntable: 1.91 resamples the drawn person to the 100-tall preview through `0x593775` (`[0x672054] / w` across, `100.0 / h` down, `[0x66674c]`) | The port draws the person straight at the preview's size, with no resample | Not measured: there is no port of this call for the rule to land in | **Follow-up** (`sims-people`, with the call itself) |
| Badge at 0.75 (`hud/work.rs`) | `sims-ui` `resample.rs` | No: one axis scale | No change; no Track A follow-up |
| House-save thumbnail at 0.25 and 0.125 (`0x4b1ca6`, `0x4b2034`) | `sims-game` `capture_lot_thumbnail` / `downsample_canvas_to_565`, its own downsampler, not a `0x4ba79c` port | Plausible: a height that is a multiple of 4 or 8 over a width that is not | **Follow-up** (`sims-game`) |
| HTML export (`0x4b23be`, `0x4b29b5`) | not ported | — | — |

**Proof for the neighborhood half path.** Both axes are scaled by
`ceil(n * 0.5) / n`.

- An even side gives exactly 0.5 and a width of 2.
- An odd side of 3 or more gives `(n + 1) / 2n`, over 0.5, and a width
  under 2.
- So, for an image at least 2 wide, only an odd width over an even height
  spills: the horizontal spacing is 4, and the vertical row needs 5 taps.
- At an exact 0.5 every centre is `2i`, an integer. The fifth tap is
  `2i + 2`, at distance exactly 2, weight 0. It is replaced by the next
  row's first tap, `2(i + 1) - 2`, also at distance exactly 2, weight 0.
- Both weights are 0, so the colour key, the sum and the result are
  unchanged.
- An image 1 wide is the exception. Its across scale is 1, so the spacing
  is 3, and an even height's 5-tap rows lose 2 taps, one of them nonzero.
  That is visible.

The census below confirms this for every side up to 1024. Images 2 or
more wide spill in 261,632 cases, and none of them changes a tap of
nonzero weight. All 1,021 visible cases are 1 wide. The installed `BMP_`
512 files all have even widths, never 1. So `resample_half_565` stays as
it is.

**Census for `fit`.** This is a single-precision model of `0x4ba79c`'s
spacing and taps (a throwaway program, not committed, with the arithmetic of
`preview::contributions`). It takes one scale, `cell / w`, for both axes,
over every rect `w` by `h` up to 199×199 with `w > cell` and `h ≠ w`.
"Visible" means some replaced tap differs from the one it replaces and
one of the two has nonzero weight.

| Cell | Rects that spill | Visible |
| --- | --- | --- |
| 16 | 5,290 | 4,679 (first: 33×35) |
| 32 | 1,145 | 848 (first: 65×67) |
| 37 | 1,059 | 775 (first: 75×77) |

Which of these rects `fit` actually hands over depends on where the
squared rect meets the surface's edge. So the rule is ported rather than
argued away.

### The port

- `sims-render`: `preview::slot_spacing` and `preview::share_slots`.
  `resample` reads its down taps through them, with the across pass's
  spacing.
- `sims-people`: `hermite_slot_spacing` and `share_hermite_slots`.
  `hermite_resample` reads its vertical taps through them.
- Both are the identity when no row has more taps than the spacing, which
  covers every square rect and crop. In `sims-render` no output that was
  right before changes, and the ratchet is byte-identical.
- `sims-people` also took two fixes the shared slots showed it needed
  (Sol review):
  - `build_hermite_taps` now rounds as the executable does: a
    single-precision scale and width, and the asymmetric bounds above.
    In exact arithmetic a 14 → 4 crop has a width of 3.5 and row 1 takes
    rows 0..=7. 1.91's width is 3.4999998, so it takes rows 1..=6 and the
    spacing is 7. Without this fix, sharing slots would wrongly cut a
    square crop's eighth tap.
  - The 5-6-5 path (`quantize_565`, the `BMP_` portraits) now filters
    each pixel as `sims-render`'s `filtered` does (`filter_565`). Each
    channel's sum and the weight's are stored as single-precision floats
    after every tap (`0x4bade4..0x4bae03`, `0x4bb23f..0x4bb261`). A pixel
    under 0.46875 in all is 0 (`0x4baeca`, `0x4bb322`). Otherwise each
    sum is divided by the weight's (`0x4bb322..0x4bb343`). For example,
    at the `BMP_` 2004 size (80 → 23), reds 176, 88, 216, 232, 224, 24 and
    200 in columns 28..=34 give 184 in column 9, where the old
    double-precision sums gave 176.
  - The modern paths (unquantized or premultiplied) divide only a row that
    shared slots by its weights' sum. So a flat colour stays flat through
    a spilled row.
  - The new tap rounding applies on every path. So a modern-path pixel can
    move by one level where single and double precision disagree: for
    example, an unquantized 46 → 100 resize with red 125 at column 29
    gives 4 in column 65, where it gave 3. Those paths draw the modern
    Create-a-Family preview, not a 1.91 output, so no capture pins them.
  - The install tests that compare generated portraits with the
    installed `BMP_` resources still pass.
- Tests:
  - `assets::tests::the_down_pass_shares_the_across_slot_spacing` checks
    the spacing values, the overwrite order, and a 3×65 rect at 0.49:
    2×32 out, across spacing 4, rows of 5 taps.
  - `caf_preview::tests::vertical_taps_share_the_horizontal_slot_spacing`
    checks the same case through `hermite_resample`. Rows that spill read
    the next row's first tap, the last row keeps its own, and the output
    follows the shared taps where they differ from unshared ones. A flat
    colour, 128 grey (exact in 5-6-5), stays 128 on both paths.
  - `caf_preview::tests::the_565_path_sums_in_single_precision` pins the
    80 → 23 case above.
  - `caf_preview::tests::hermite_taps_round_their_bounds_as_the_executable_does`
    pins the 14 → 4 case above and checks that sharing leaves square
    crops alone.

`sims-ui/src/resample.rs` needs no follow-up for Track A. Its only caller,
the 0.75 badge, scales both axes alike.

## 2. Item 15: the portrait-stub atlas (`0x4e7082`) and its siblings

### What 1.91 does

`0x4e9260`'s caller `0x4e92a8` loads the type's `BMP_` 2002 strip.

1. `0x4e934c` stores the strip as portrait-table slot 0
   (`0x4e899e(entry, 0, …)`, at `entry + 0xc`).
2. If the UI bitmap 4600 template is loaded (`[0x6f26a8]`, by
   `0x4e89e6` with ID `0x11f8`), `0x4e936f` composites the strip
   through `0x4e7082`.
3. The composite is stored as slot 1 (`entry + 0x14`). `0x4e92a8` returns
   slot 1 (`0x4e92de`, `[esi+0x14]`).

So the atlas is what 1.91 shows wherever `0x4e92a8` is asked for a face.
Its callers include the dialog icon (`0x4363d1`), which takes its top-left
45×45 cell (`0x4363e8`).

`0x4e7082`:

- makes a 16-bit surface (`0x4369ab(4)`) of
  `4 * [0x6f2650]` by `3 * [0x6f2654]` = 180×135. The globals
  `0x6f2650..0x6f2664` are 45, 45, 5, 2, 35 and 41;
- blits the template three times down (`0x4e716d..0x4e7196`);
- then, for each of 3 rows (`[ebp+0xc]`, `0x4e722e`) and 4 columns
  (`ebx` = 4, x += 45 at `0x4e7214`), blits the strip's first third into
  the cell at (5, 2), 35×41;
- `0x4e719f` reloads the source rect from the strip at the top of every
  row. So `0x4e7228`'s advance to the next third is lost, and all twelve
  cells show the first third. The source rect is
  `(l, t, l + (r - l) / 3, b)`.

The blit is the bitmap's vtable `+0x9c` = `0x5dee3e` (vtable
`0x673d4c`). For a 16-bit destination it clips the destination rect and
shifts the source by the same deltas. It then calls:

- the DirectDraw wrapper `+0x1c` = `0x605184`, which is
  `IDirectDrawSurface::Blt(dst, src surface, src rect, DDBLT_WAIT | key, fx)`,
  so a source rect of another size is **stretched** to 35×41;
- or the software copy `0x60639c`, which copies 1:1 with no scaling. It
  is taken only for an 8-bit run-length source (`0x6063fc..0x606416`),
  which a `BMP_` strip is not.

The install's `BMP_` 2002 strips are 105×41 (422 files, third 35×41, an
exact fit) or 74×37 (162 files, third 24×37). On the DirectDraw path, the
usual one, a 74×37 strip's face is stretched to 35×41.

### The live port

`sims-ui` `household/faces.rs` `Faces::portrait` composites a template
4600 cell with the face at (5, 2), clipped to 35×41 and copied 1:1. That
is the atlas cell for a 105×41 strip. For a 74×37 strip it differs: the
port shows 24×37 unscaled.

`dialog/icons.rs` `resolve_person_portrait` instead scales the whole face
(`normalize_face_45`, nearest) to 45×45 over SimStub 4992. 1.91 shows the
atlas's first cell there.

### The 8 addresses

| Address | What it is | Disposition |
| --- | --- | --- |
| `0x4e719f` | The per-row reload of the strip's source rect (so every row takes the first third) | **Ported** in `Faces::portrait` (one face for every cell) |
| `0x4e7228` | The lost advance to the next third | **Ported** (no advance) |
| `0x6f2650` | Cell and face geometry, 45, 45, 5, 2, 35, 41 (`0x6f2650..0x6f2664`) | **Ported** (`faces.rs` `FACE = [5, 2, 35, 41]`, 45×45 cells) |
| `0x4b7cf4` | Locks a surface (vtable `+0x20`, argument `0x40`) and hands its rect to `0x4b7d93` (`0x4b7d75`). The portrait generator calls it at `0x4e906c` | **Deliberately dropped**: surface locking. Its encoder is ported (next row) |
| `0x4b7d93` | 16-bit surface to a 24-bit bottom-up BMP in memory (`bfSize` 0; 5-5-5 through `0x438ed1`, masks `0x7c00`, `0x03e0`, `0x001f`, or 5-6-5 through `0x438ef6`, by the display's pixel format, `[0x6e48bc]+0x34`) | **Ported**: `sims-vm` `caf::encode_bmp24` (`bfSize` 0), after `sims-people`'s 5-6-5 quantization. The 5-5-5 branch is dropped: the port always draws 5-6-5. It is reached from the portrait path (`0x4e906c` → `0x4b7cf4` → `0x4b7d75`) and from the house-save thumbnail writers (`0x4b1eb5` in `0x4b1ca6`, `0x4b2241` in `0x4b2034`), which `sims-game` writes its own way (section 1) |
| `0x4e83b8` | Rect translate (`0x524e04`): adds a point to all four sides | **Deliberately dropped**: the portrait generators pass (0, 0), an identity |
| `0x4368fc` | The dialog's named icon (the named-bitmap path `0x4368b6..0x436930`): a `gz` bitmap's width taken as a quarter when its category has two letters | **Ported**: `sims-ui` `dialog/icons.rs` named-icon crop (`0x4368ff..0x43690f`) |
| `0x436930` | The same bitmap's colour key `[0x6f2ab4]` (vtable `+0x68`) | **Ported**: same place, `image.key(KEY)` |

**Follow-ups for Track A (`sims-ui`), not done here (the scope excludes
`sims-ui`):**

1. `Faces::portrait`: stretch the strip's third (`width / 3` by height)
   to 35×41, as DirectDraw's `Blt` does, rather than copying it 1:1. This
   matters for the 162 strips of 74×37. The wrapper sets no sampling rule
   (the driver chooses), so nearest-neighbour would be a port choice.
2. `resolve_person_portrait`: show the atlas's first cell (template 4600
   cell 0 plus the face at (5, 2) 35×41), as `0x4363d1..0x4363e8` does,
   rather than the face scaled to 45×45. Check first that the 4992 backing
   draws under it as before.

## 3. The 34-address rescan

| Address | 1.91 (verified) | Disposition |
| --- | --- | --- |
| `4e719f`, `4e7228`, `6f2650`, `4b7cf4`, `4b7d93`, `4e83b8`, `4368fc`, `436930` | Section 2 | Section 2 |
| `5c80eb` | Builds the type → extension alias table. The image alias is `.bmp` then `.tga` (`0x6fe85c`, `0x6fe858`) | **Ported**: the listing half is `sims-content` `people/registry_load.rs` (every `.bmp` stem, then every `.tga`). **Ported here**: the loader half (`5c9a3b`) |
| `5c1a18` | Appends an extension to an alias list; 2 if the type is unknown, 3 if already listed | **Dropped**: container code; the port fixes the resulting order |
| `5c2594` | A vector `push_back` | **Dropped**: container code |
| `5c9a3b` | Loads a texture through `0x5c1c65(path, image type, name)`. `0x5c1c65` tries `.bmp` on every folder of the texture path before `.tga` (`0x5c1c8f..0x5c1cb5`). A `.bmp` is decoded by `0x5c9b34`, a `.tga` by `0x5cb16b` | **Ported here**: `sims-people` `appearance::load_texture`. Before, it read only `.bmp`, so a `.tga`-only texture fell back to the built-in material. A folder whose file cannot be opened is passed over (`0x5c22f0` fails, `0x5c1cfd..0x5c1d24` go on); a file that opens but does not decode ends the search (`0x5c9abd..0x5c9ac4`). The per-folder `<name>/_*_.<ext>` search (`0x5c20a7..0x5c2147`) is not ported: no installed texture uses it. Tests: `a_texture_is_a_bmp_on_the_whole_path_then_a_tga`, `a_texture_that_cannot_be_opened_is_passed_over_but_one_that_cannot_be_decoded_is_not`. `sims-content/src/assets.rs` cited the search as `0x5c9a3c`, mid-instruction; it now cites `0x5c9a3b` |
| `5835c9` | Detaches a suit slot (`0x599469`), clears it and marks the skeleton's geometry dirty (`+0x98`). Called after the new suit attaches, not when the lookup misses | **Ported**: `sims-vm` `outfits/dress.rs` `bind_slot`. The dirty flag is a geometry cache; the port rebuilds each draw |
| `5a39d2` | Lazily loads an indexed clip and always marks the entry attempted (`+0x2c = 1`, `0x5a3a5d`), even when its catalog is missing | **Needs port, `sims-content`** (`animations.rs`): it needs `.ndx` entries replayed with lazy state per entry. The skeleton twin (`0x5a3810`) is ported. It matters only for an index naming a missing catalog, which the Complete Collection's does not. Not small; low priority |
| `5b9c9f` | Whether a directory is mounted: normalized (`0x5b96c8`) and looked up exactly | **Ported**: `sims-content` `search_paths.rs` `mount_key`, `file_table.rs` |
| `59e17a` | Inside the avatar library's constructor `0x59e08d`, after the mesh, motion and index aliases (`0x59e10b..0x59e175`) | **Ported**: `sims-people` `appearance.rs` (motions), `sims-content` `people/skeleton_files.rs` (meshes), `assets.rs` (index) |
| `42814b` | The house load (`0x428041`) selects the first family numbered 0 before the inner read | **Ported**: `sims-sim` `load.rs` `clear_family` with `sims-vm` `person_factory.rs` `family_zero_members` |
| `447a32` | The arrival's star marker reads the Superstar bit `0x40` before the selected, person and fame tests (`0x44752e`) | **Ported**: `sims-vm` `selection.rs` |
| `4c8d5c` | A sprite frame's rect: SPR# below 999 by `0x4c19b1`, SPR2 above 999 by its words, 999 or none empty | **Ported**: `sims-render` `assets/preview.rs` |
| `590cbd` | The person draw's Dress call (`0x590cb8`, force 0) after the `+0xd8` refresh | **Ported**: `sims-vm` `frame.rs` |
| `58fa82` | The animator tick's head-slot tail: the held object at the head bone times the placement | **Ported**: `sims-people` `bob.rs`, `lot/drawing.rs` |
| `59824f` | Layer update (`0x597c4c`): a translation sample; bone `+0x130`/`+0x150` generation counters | **Dropped**: cache counters. The sampling is in `sims-sim` `pose.rs`, `animator.rs` |
| `585beb` | The ordinary graphic's visibility test (vtable `+0x6c`): view culling into `+0x109` | **Dropped**: view culling. Its one simulation-facing use is handled conservatively in `sims-vm` `animator.rs` |
| `584898` | The ordinary graphic's destructor; clears the followed person if it is this one | **Dropped**: destructor. Its one visible effect, ending the follow, is in `sims-game` `game/commands.rs` |
| `432387` | Object destructor: `operator delete` of `+0x120` after `0x584898` | **Dropped**: Rust ownership |
| `455e97` | A body-string set: STR# at language 0 (disk language 1), padded to 2 entries | **Ported**: `sims-people` `house.rs` `body_strings`, `bob.rs` |
| `5c38f0` | A bare `ret` (an empty matrix destructor) | **Dropped**: no-op |
| `58598c` | The ordinary graphic's refresh (vtable `+0x54`): clock, finished layer, skin update, pose | **Dropped** for ordinary graphics as presentation; the head-slot bobs are posed in `sims-people` `bob.rs`, and the person refresh is in `sims-vm` `animator.rs` |
| `596489` | Not an instruction boundary (inside `mov [ebp-4], ebx` at `0x596487`, in a line reader); the legacy citation is a typo | **Dropped**: the pose composition it meant is `sims-sim` `pose.rs` (`0x59615b`) |
| `58486d` | The graphic's placement-matrix getter (`lea eax, [ecx+0x38]`) | **Ported**: `sims-people` `bob.rs` |
| `59934b` | Skin geometry rebuild when forced or dirty | **Dropped**: geometry cache |
| `5a1103` | A model's render box; with no appearances it keeps the last one | **Dropped**: culling cache; no person in the install has zero appearances |
| `413f86` | Startup's `push 1 … pop edi` (`0x413f7d..0x413f86`), passed at `0x41415f` to `0x43ae81`, which sets the catalog's `+0x1240` | **Ported here**, with `43a81e` |
| `43a81e` | The object catalog's constructor: `+0x1240 = 1` (`0x43a9fc`), `+0x1241..+0x1243 = 0` | **Ported here**: `sims-content` `Catalog::passes_over`. The scan drops a definition whose word 16 (`+0x20`) is not 0, as `0x43ba52` does at `0x43baba..0x43badb`. It registers nothing, replaces no GUID and does not keep its file held. `0x43badb` also jumps past the semi-global link lookup (`0x43bb61..0x43bb71`), which runs once per registered definition, so a file that registers nothing links nothing. The neighborhood's character splice (`sims-vm` `lifecycle/store.rs`), which registers newly added character files without rebuilding the catalog, applies the same rule. Test: `catalog::a_definition_with_word_16_set_is_not_registered`. `+0x1243 = 0` was already the only path modelled |

The install holds seven definitions with word 16 set: four shutter
definitions in one base-game file and two lamp files' main definitions.
No saved house, neighborhood or character file names any of their GUIDs.
Before this change the shared catalog registered them, so they could
resolve by GUID where 1.91 resolves nothing. `sims-ui`'s house panel
already re-applied the filter for its master search. It could now read
masters from the catalog (optional, `sims-ui`).

## 4. #764 follow-ups

- **Floor categories** (`sims-content/src/surfaces.rs`) read
  `Iff::resource_label_bytes`, the label the table entry holds
  (`0x41cbe8`): the resource map's when the file has one. Only the first
  byte counts (`0x49fd95`). The installed floor files' categories are
  unchanged (the install tests pass with `SIMS_INSTALL`).
- **`sims-people/src/rig.rs`**: `Pose::world`'s doc now states the
  reader's rule (`0x599028`): the first bone is a root, a later bone whose
  parent is not yet added is another root, and there is no cycle.

## Follow-ups

- **`sims-ui` (Track A):** the two portrait items at the end of section 2.
- **`sims-people`:** the live turntable's resample (`0x593775`), with the
  shared slots, if the port ever resamples it as 1.91 does.
- **`sims-game`:** the house-save thumbnail downsampler (0.25 and 0.125)
  is its own resampler, not a `0x4ba79c` port. Port `0x4ba79c` there,
  including the shared spacing.
- **`sims-content`:** `5a39d2`, lazy indexed clips with the "attempted"
  flag.

## Verification

- `cargo fmt --all -- --check`
- `cargo clippy --release --workspace --all-targets -- -D warnings`
- Three rustdoc `-D warnings` builds:
  - `-p sims-render -p sims-people -p sims-content`
  - the same with `--document-private-items`
  - `--workspace`
- `cargo test --release` for `sims-render`, `sims-people`, `sims-content`,
  `sims-vm`, `sims-ui` and `sims-game`, with every `SIMS_*` unset and with
  `SIMS_INSTALL` and the capture variables set
- The ratchet: 28 scenes byte-identical, `ratchet.txt` unchanged
- `python3 scripts/check_repository.py --history HEAD` = 0
- The two censuses in section 1: `fit` at cells 16, 32 and 37 over rects
  up to 199×199, and the half path over sides up to 1024
