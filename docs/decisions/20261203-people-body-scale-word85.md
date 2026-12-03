# sims-people draws a person at the body scale of person data word 85

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-people/src/person.rs`: new `BODY_SCALE`, `body_scale`,
    `drawn_body_scale` and `scale_body`, with their tests
  - `crates/sims-people/src/lot/posing.rs`: the drawn parts are scaled
  - `crates/sims-people/src/lot/keys.rs`: the pose cache key holds the scale
  - `crates/sims-people/src/attach.rs`: `Attach::scaled`, with its test
  - `crates/sims-people/src/lot/drawing.rs`: held objects follow the scale
  - test: `crates/sims-people/src/lot/tests/caches.rs`
- **Closes:** "the scale matrix's readers" left open by
  `20261202-sims-vm-batch-4-final-191-parity.md` (#723, row 11), and item
  6(b), "Body scale", of `docs/legacy-mining-audit.md`, for the draw. The
  simulation's side (when the scale is sampled, and the head's
  measurement) is left as a cross-crate hook (see Residuals).

Everything here was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`), from the disassembly only.
This ADR claims no new live-capture coverage. No installed person has a
word that scales them (see the census), and every ratchet scene is
unchanged (see Verification).

## Context

1.91's person tick (`0x45cc8c`) sets the scale of the person's body from
person data word 85 (`+0x636`). #723 found that the tick's scale step
draws no random numbers and writes nothing but the matrix, and left open
who reads that matrix. The port
drew every person at their natural size.

## The tick (`0x45ccbd..0x45cd0b`)

The scale is set only when object word 34 (`+0x8e`) is 0 and the tick's
argument is a multiple of 10 (`0x45cca8..0x45ccbb`). Then:

1. The word is sign-extended, loaded as an integer and multiplied by the
   float at `[0x667420]` (`0x3c23d70a`, 0.0099999998).
2. The product, as it is in the register, must be above the double 0.4
   (`[0x667418]`) and below the double 10.0 (`[0x667410]`). Otherwise the
   tick does nothing, and the body keeps the scale it had.
3. The product is stored as a float. The person's graphic (virtual
   function `+0x8c`) hands over its body node (its virtual function
   `+0xac`), and `0x5a0932` is called on the node with the same float
   three times. The scale is uniform.

The simulation's tick runs with the FPU's precision control set to single
precision, as Direct3D sets it (see
`20261113-load-runs-first-tick-rooms-have-light-scores.md`, whose trace
shows it for the room update in the same tick). The control word was not
checked live at the person tick itself, so the exact sample is
conditional on that control. With it, the product is rounded to a float
before it is compared. The `fst` at `0x45ccd6` stores the
float between the two compares and leaves the register as it was. Under that rounding:

| Word | Stored scale (bits) | Applied |
|---|---|---|
| 40 and below, 0, negatives | 0.39999998 for 40 (`0x3ecccccc`) | no |
| 41 | 0.41 (`0x3ed1eb85`) | yes |
| 99 | 0.98999995 (`0x3f7d70a3`, one unit below the float nearest 0.99) | yes |
| 100 | 1.0 (`0x3f800000`) | yes, as the identity |
| 999 | 9.99 (`0x411fd70a`) | yes |
| 1000 and above | 10.0 for 1000 (`0x41200000`) | no |

Word 1000 is the only word for which the precision control matters. In
64-bit precision its product, 9.9999998, would be below 10 and applied.

## The node's matrix (`0x5a0932`, `0x5a0646`)

`0x5a0932(sx, sy, sz)` compares each of the three scales with 1.0
(`[0x666748]`). If all three are within 1e-6 (`[0x67343c]`, `0x358637bd`)
it copies the identity at `0x6fe720` into `+0x68..+0xa8` and the word at
`[0x6fe760]` into `+0xa8`. Otherwise it builds a diagonal matrix of the
three (rows by `0x462d24`, converted by `0x5c37a0`), copies it into `+0x68`,
and copies its word `+0x40` into `+0xa8`. The node's constructor
(`0x5a0646`, from `0x584a78` and `0x588367`) calls `0x5a0932(1, 1, 1)` at
`0x5a06bf`. So a node starts at the identity. Only `0x45cd0b` and
`0x5a06bf` call `0x5a0932`.

## Who reads it

In the node's own code (`0x5a0646..0x5a108f`), `+0x68` is named in ten
places:

- **Constructor** (`0x5a0680`).
- **Destructor** (`0x5a0901`).
- **`0x5a0932`'s two branches** (`0x5a0990` and `0x5a0a2b`), which write it.
- **`0x5a0fd9`**. This is a different object's `+0x68`, at the node's
  `+0xc`.
- **Five readers.** Each multiplies the scale by a matrix it is given
  (`0x49b87c`, scale first; `0x462af3` works rows).

Points are rows, so a vertex is scaled in the skeleton's frame, about its
origin, before it is placed. The five readers fall into three groups.

| Reader | Called from | The product goes to | Effect |
|---|---|---|---|
| `0x5a0e32` | `0x58554a` (a graphic's set-matrix, `0x585515`, which first keeps the matrix at the graphic's `+0x38`) | the skin (`+0x1c`, `0x5a0eac`), the mesh's draw (`0x462ecd`) | the body is drawn scaled |
| `0x5a0ef5` and `0x5a0ffd` | the person animator's tick (`0x58f6c1`, `0x58f6df`, with its `+0x38`), the graphic's update (`0x585b47`, `0x585b6e`), `0x56da6e` | as above; `0x5a0ef5` also updates the skin's layers and pose (`0x5992b3`, `0x5994c3`) | the body is drawn scaled |
| `0x5a0a8a` | `0x585c65` (virtual function `+0x6c`), `0x590bee` | the eight corners of the skin's box (`+0xbc`, `0x59a421`), projected (`0x5c39a0`); the screen box, widened by a quarter, is tested against a rectangle | whether the person is on screen (animator byte `+0x109`) |
| `0x5a0c68` | `0x585cbc` (the graphic's screen box), `0x4ab440` (the house view) | the same corners, as an integer screen box | the person's box on the screen |

The matrix the animator keeps at `+0x38` is the model matrix. The
person's place (virtual function `+0x60`, which is `0x592132` in the
person's vtable `0x671ee4`) hands it to virtual function `+0xb8`. That is
`0x585515` in both the person's vtable and an object graphic's
(`0x671d6c`). That matrix is not scaled. The skin's matrix (`+0x1c`, set by `0x5a0eac`
to scale × model) is. Each other reader takes one or the other:

- **The censor's boxes** (`0x591076..0x591242`). The deformed vertices of
  the censor boxes (deformed in the skeleton's frame, `0x599bf2` →
  `0x59a020`) are projected through the animator's `+0x38` times the view
  (`0x5910ec..0x5910f7`). So the censor's rectangle is **not scaled**.
- **The censor's depth position** (`0x59105c..0x5910a6`). The censor's
  position is bone 1 (`0x59910a` with 1) times the skin's matrix. The skin
  pointer is saved at `0x590c89..0x590c8f`, the position is written at
  `0x59109b..0x5910a6`, and the mosaic's depth test reads it
  (`0x4ac83a..0x4ac87e`). It is **scaled**. The port places the censor at
  the placement origin instead, not at bone 1, scaled or not. That
  difference is older than this PR (see Residuals).
- **The plumb bob** stands on the head bone's position times the
  animator's placement (`crate::bob`; `0x58dbd8..0x58dc03`). Virtual
  function `+0xb0` reads `+0x38`. It is **not scaled**.
- **Anchors** (`0x59638f`). An anchor's position is the anchor times the
  bone times the skin's matrix (`0x5963a5`, `0x5963c2..0x5963cb`), and
  `0x59640d` takes its last row. So what a person holds (`0x459e25` →
  `0x59185d` → `0x59293d` → `0x59640d`) is **placed on the scaled hand**.
  The object itself keeps its size.
- **The head's measurement** (`0x5904d2`) calls `0x59638f` at `0x590615`
  and `0x590642`. So **the simulation reads the scale too**: the angles
  the head measures, which decide when it stops following (person word
  42). See Residuals.
- **The pie-menu head** uses the person's live graphic. `0x46242e` fetches
  its body node. The draw installs a mesh matrix of its own (`0x46294b`)
  and restores the previous one afterwards (`0x462994`), so the head is
  drawn at the menu's size. The call at `0x462960` passes the mesh part's
  `+0x1c`, which `0x599c3c` has just filled with six bound floats, not the
  skin's matrix. `0x462ef3` copies them into the mesh's `+0xf8`.
- **The portraits** were not traced. The port draws them, like the pie
  head, from the body with no scale.

The port draws no shadow for a person.

## Decision

`sims-people` scales what it draws of a person and where the person's
held objects are placed, and nothing else.

- `person::body_scale(word)` is the tick's sample. It returns `Some(scale)`
  exactly when 1.91 would apply one, with the bits 1.91 stores. It
  computes with `sims_core::Ext` and rounds the product to a float before
  the compare (`Ext::single`).
- `person::drawn_body_scale(data)` gives the scale a person is drawn at.
  That is exactly `1.0` when there is no word 85, when the tick would skip
  the word, or when the scale is within 1e-6 of 1 (word 100). Otherwise it
  is the sampled scale.
- `person::scale_body(positions, origin, scale)` scales the skinned
  vertices about the skeleton root's position on the terrain, the model
  matrix's origin. A scale of exactly `1.0` returns at once, so an
  unscaled person's vertices keep their bits.
- `lot/posing.rs` calls it after skinning each drawn (uncensored) part,
  and keeps the scale with the cached pose.
- `attach::Attach::scaled(origin, scale)` scales the attach points (palm,
  head top, pelvis) the same way, and `lot/drawing.rs` applies it before
  the held objects are placed and the points are recorded for the lot
  renderer. A scale of exactly `1.0` returns the points unchanged.
- The bones stay unscaled. So the censor (`parts::censored` skins its boxes
  from the bones itself) and the plumb bob are as before. The draw order
  and the lamps read the root, which scaling about the root does not move.
- The pose cache key (`PoseCacheKey`) now holds the scale's bits. A new
  scale skins the parts again.

Normals are not changed. Under a uniform scale they keep their direction
(see Residuals for their length).

`sims-render` needs no change. Its `Censored` bounds come from the
censor's boxes, which are unscaled. Held objects reach it through the
attach points `sims-people` hands over (`PersonAttach`). `sims-vm`, `sims-sim` and `sims-game` are not
touched.

### Census

Of the person records in the Complete Collection install's nine
`Neighborhood.iff` files (counts only):

- 183 records are version 10 with person data, and all have word 85 = 0.
  The tick skips 0, so they are drawn at the identity.
- 280 records are version 10 with no person data.
- 170 records are version 4, which has only 80 words.

Nothing in this PR checks which scripts write word 85 during play.

## Test (install-free, synthetic)

In `person.rs`:

- `a_body_scale_word_applies_from_41_to_999_as_1_91_rounds_and_compares_it`
  checks:
  - the skipped words: `i16::MIN`, -100, -1, 0, 1, 39, 40, 1000, 1001 and
    `i16::MAX`;
  - the exact bits for 41, 50, 99, 100, 101, 150, 200 and 999;
  - that 99's bits are not 0.99's.
- `a_person_is_drawn_unscaled_unless_their_word_applies_a_scale_other_than_one`
  checks that each of these draws at exactly `1.0`: no data, data too short
  for word 85, and the words 0, -50, 40, 100 and 1000. It also checks that
  41, 99, 101 and 999 draw at their sampled bits.
- `a_scaled_body_grows_and_shrinks_about_the_point_it_stands_on` checks
  three things:
  - At word 100, every vertex keeps its bits.
  - At words 50 and 200, the origin stays put and each offset from it
    halves or doubles exactly.
  - At 41 and 999, a head 5 units up stands at 5 × 0.41 and 5 × 9.99.

In `attach.rs`, `a_scaled_body_moves_its_attach_points_with_it` checks
that a scale of 1.0 keeps the points, and that 0.5 and 2.0 scale each
point's offset from the origin exactly.

In `lot/tests/caches.rs`, the pose cache key misses when only the scale
changes, from 1.0 to word 50's.

## Residuals

- **When the scale changes, and stickiness.** 1.91 samples the word only
  on every tenth tick, and only while object word 34 is 0. It keeps the
  last scale it applied when a later word is skipped (0, a negative word,
  40 or less, 1000 or more), and a new node (`0x5a0646`, when the graphic
  is made) starts again at the identity. The port reads the word at every
  draw, so:
  - a scale can show up to nine ticks early, or longer while object word
    34 keeps the tick from sampling (`0x45cca8`);
  - a skipped word draws at 1.0, where 1.91 keeps the previous scale.

  Matching this needs the applied scale kept as simulation state, next to
  the animator (`sims_sim::animator::Animator`, ticked by `sims-vm`'s
  `tick.rs`), and saved with it. That is a hook in `sims-sim` and
  `sims-vm`, outside this PR's scope. `sims-people` would then read the
  kept scale instead of the word.
- **The head's measurement, in the simulation.** `sims_sim::head`
  measures the head's angles from anchors placed by the model matrix
  (`anchor_point`). 1.91 places them by the skin's matrix, which carries
  the scale (`0x5904d2` → `0x59638f`). For a scaled person the angles,
  and so person word 42 and when the head stops following, can differ.
  For an unscaled one they cannot, since the skin's matrix is then the
  model matrix. Fixing this means passing the body's scale to the head's
  model in `sims-sim`/`sims-vm`, together with the kept scale above. It
  is a cross-crate hook outside this PR's scope.
- **The censor's depth position.** 1.91 places the censor at bone 1 times
  the skin's matrix (`0x59105c..0x5910a6`). `parts::censored` gives the
  placement origin (`cached.root`), whatever the scale. The bone, and the
  scale of its offset from the origin, are both missing. The first is a
  difference older than this PR that changes unscaled people too, so this
  PR leaves it. Fixing both is one change in `parts::censored`.
- **Screen bounds.** The on-screen test (`0x5a0a8a`) and the screen box
  (`0x5a0c68`) are scaled in 1.91. The port has neither for people. It
  draws every person whose tile is shown and clips by pixel. Animator byte
  `+0x109` is presentation that `sims-vm` does not keep (#723). So a grown
  person whose scaled box leaves the screen is still posed fully here.
- **Lighting of a scaled body.** 1.91 hands the scaled matrix to the
  mesh's draw (`0x462ecd`). Whether the normals that light the body take
  the scale's length was not traced. The port lights with unit normals.
- **Rounding of a scaled body.** 1.91 multiplies the scale into the matrix
  first (`0x5a0e61`) and transforms each vertex once. The port scales
  points that are already placed, in `f32`. For a scale other than 1.0
  the low bits can differ. At exactly 1.0 nothing is computed.
- **Upper levels.** The pivot is the model matrix's origin. On a level
  above the ground, that origin includes the level's rise. The port adds
  the rise after posing (`View::place_on`), which is a translation and
  gives the same pivot.
- **Readers outside the node's code.** The audit covers the node's own
  methods, the callers listed above, and the readers of the skin's matrix
  named above. It did not check every reader of the skin's `+0x1c` or that
  no other code reads a node's `+0x68` directly.
- **Live coverage.** Unverified. No capture is known that has a scaled
  person.

## Verification

- `cargo fmt --all -- --check` and `cargo clippy --release --workspace
  --all-targets -- -D warnings`.
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p sims-people -p
  sims-render`, public and `--document-private-items`: 0 warnings.
- `cargo test --release -p sims-people -p sims-render` with `SIMS_INSTALL`
  unset: all pass, and nothing is left in `$TMPDIR`.
- With `SIMS_INSTALL` and `SIMS_RATCHET` set, the ratchet reports 28/28
  `ratchet: ok`, and `ratchet.txt` is untouched.
- `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
- `scripts/check_repository.py --history HEAD`: 0 violations.
