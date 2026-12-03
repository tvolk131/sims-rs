# Render, sim and core 1.91 residuals

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-render/src/{lot.rs, grass.rs, depth.rs}`
  - `crates/sims-render/src/scene/floors.rs` and `scene/tests/floors.rs`
  - `crates/sims-render/src/build_preview/tests.rs`
  - `crates/sims-sim/src/{load.rs, head.rs}` (documentation only)
  - `crates/sims-core/src/float.rs` and `float/tests.rs`
- **Amends:** the "Residual found in review" section of
  `20261202-visual-parity-pass-6-ratchet-outliers.md` (#705), which this
  entry traces and closes. It also brings three stale doc comments in line
  with #700 and #707.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
`crates/sims-game/tests/ratchet.txt` is unchanged, and all 28 ratchet scenes
stay byte-identical. No crate outside the three named above changes.
`first_half_holds` gains a `segments` argument and `view_segments` is new.
`grass.rs`'s private `rotate_bits` is replaced by `view_segments`.

All addresses are Complete Collection 1.91, read from the image at base
0x400000.

## Decision 1: the floor pass reads the wall cell's view record

`0x467690(level, x, y)` hands render code the wall cell in the view's
frame. It reads the lot's record (`0x4795c5`, 0x2c bytes: segments at `+0`,
the record's rotation at `+0x24`, flags at `+0x28`). The record starts at
rotation 0: `esi` is zeroed at `0x53b996` and stored at `0x53ba2e`. The
function then turns the record to the view's rotation with `0x53bbf8`,
which takes the difference mod 4 and does nothing for 0.

The turn itself, `0x53bc11`, rebuilds the segment mask one bit at a time:

1. It starts at the lowest set bit (`0x53bc4d..0x53bc61`).
2. It maps the bit through the table at `0x6f4670`, read as
   `4 * (64 * turns + bit)` (`0x53bc7d..0x53bc8a`). Edges step west →
   north → east → south. The two diagonals swap on odd turns.
3. It steps to the next set bit only while that bit is below `0x20`
   (`0x53be39..0x53be4b`).

So `ASCENDING` (`0x20`) survives the turn only when it is the cell's only
segment. If it shares the cell with any lower bit, the view record loses
it at rotations 1 to 3. `DESCENDING` (`0x10`) is below the cut, so it is
always turned.

Four render consumers read that record:

- **Floor pass** `0x4af4d5`. It tests bit `0x10` at `0x4af4e7` and bit
  `0x20` at `0x4afae4`. With neither, it takes the whole-tile path
  (`0x4aff8d`).
- **Tile draw** `0x4ada1c`. Its split light is at `0x4adb94` and
  `0x4ae05a`.
- **Split-room light** `0x467482` / `0x467549`. It takes the descending
  test when the view record has `0x10` (`0x4675ab`), and the ascending test
  otherwise. A turned triangle of 0 takes the first half. Anything else
  takes the first half on a match and the second otherwise
  (`0x467636..0x467642`).
- **Grass shading** `0x4a4b85`. It reads only `NORTH` (`0x4a4b94`).

The wall draw-list builder (`0x53f51b` / `0x53f583`) reads the lot-frame
record directly, so walls and cutaway do not go through the turn.

The port now models this with `lot::view_segments(segments, rotation)`.
A literal transcription of `0x53bc11` with the dumped `0x6f4670` rows
checks it for every 6-bit mask at rotations 0 to 7. The changes:

- The floor pass splits on `view_segments(..) & (ASCENDING | DESCENDING)`.
- `first_half_holds` picks its test from the view record's `DESCENDING`.
  Before, it used the parity of the turned triangle, which is the same
  thing for any cell with one diagonal.
- Grass reads `view_segments(..) & NORTH`. Before, it used its own
  rotation helper, which gave the same edges.

Synthetic tests render `ASCENDING | {WEST, EAST, SOUTH | NORTH}`. Each is
split at rotation 0 and whole at 1 to 3. `ASCENDING` alone and
`DESCENDING | EAST` are split at every rotation.

**Why the ratchet does not move.** Shipped content cannot reach the
lost-diagonal state:

- The wall tool's add-segment check, `0x53beb7`, refuses a diagonal
  together with anything else.
- A scan of the Complete Collection's houses (671 that `House::load`
  accepts, 58 it skips) found 2056 diagonal cells. None also has another
  segment, and none has `0x30`.

The split-tile fixtures in `build_preview/tests.rs` and `lot.rs` now set
the diagonal their halves part. Before, they had none, which only the old
parity rule tolerated.

## Decision 2: `Depth::unproject` and `Depth::point` documentation

The doc comments now match what is traced.

**`Depth::unproject`** is the original's whole unprojection. The
level-specific steps belong to the caller (`sims_game`'s pick):

- Level classification by height: `0x4b07b3`, at 9.300511 a floor, with
  twice that for level 3.
- The 8/3-fine correction on level 2: `0x4a990a`, `0x4a9913..0x4a99a1`.
- The same-level check, `0x4a99b1`, and the outer-ring check, `0x4a99c2`
  (`0x422632`), with fallback `0x4a99f9`.

The `level` argument above 1 inverts the port's own per-level depth and
floor height, which has no original counterpart. The doc says so. It
matches #707, which made the pick pass level 1.

**`Depth::point`** keeps `LEVEL_DEPTH` (−967 a floor). 1.91's model offset
is different:

- `0x5922d2..0x592394` takes (level − 1) × (0.5, 9.300511, 0.5) from
  `view + 0x170 − 12·zoom`.
- It turns that by the view's rotation (`0x5c3a20`) and adds it
  (`0x59237b..0x592391`).
- Through `Depth::point`, that comes to −993.25 a floor at every zoom.

No caller asks for a person above level 1: `sims_people` passes level 1
and lifts the person itself. The build preview's roof and corner vertices
(`roof_layer.rs`, `lot_geometry.rs`) pass their own level, and how 1.91
places those is not traced. The doc records both.

## Decision 3: `Context::global25` documentation

Each lot load builds a new simulator: `0x415cc0` → `0x46cdc6`. The init
`0x46ceb9` zeroes `[sim + 0x42]` at `0x46cf37`. The SIMI reader `0x46cfb3`
leaves it alone (`0x46cff4`, `0x46d00c`).

So global 25 is 0 at the start of every load, trips included, as #700
found. The field's doc and the Complete Collection bullet now say this. A
value other than 0 is only for a host or a test.

## Decision 4: `Ext::{atan2, cos, sin}` verified where they can be

The three notes in `float.rs` marked **unverified** are replaced by what
was traced and checked.

**The C runtime's `cos` (`0x637154`) and `sin` (`0x636de4`).** Both take
a double argument through `0x641b65`.

- **Control word.** If the caller's control word is not `0x27f`, they load
  `0x27f` from `0x689558` (`0x63716c`, `0x636dfc`).
- **The instruction.** They run `FCOS` / `FSIN`. On C2 (|x| ≥ 2^63) they
  reduce with `FPREM1` by the 64-bit 2π at `0x68955a` and run it again
  (`0x637197..0x6371a9`, `0x636e27..0x636e39`).
- **Return path.** With the fast flag `[0x703b3c]` clear they return
  through `0x641bcb`. For a caller whose word is not `0x27f`, with the
  precision exception masked and flagged, that path calls `0x641ad7`. It
  stores the result as a double and loads it back (`0x641ae0`,
  `0x641b03`). The game's single-precision word masks every exception, so
  **the runtime form returns a double**, the same form as libm's.
- **Special inputs.** An infinity returns the indefinite at `0x6dd3c0`. A
  NaN goes through `0x641b4c`.

**Inline sites.** `FCOS` at `0x5c3a38` and `FSIN` at `0x5c3a3c` (in
`0x5c3a20`), `FSIN` at `0x58f431`, and `FPATAN` at `0x5920ce`, `0x59068a`
and `0x5906e9`. These keep the register's 64-bit significand.

**Exhaustive check.** libm 0.2.16's `cos` and `sin` were run on every
float with 0 < |x| ≤ 32768, both signs. That range covers more than 16
because the snap reads the raw signed facing word (`0x454bae`), and
`0x455070` multiplies it by π (`0x673438`) and by 1/4 (`0x666a48`) without
normalising it. A 16-bit facing reaches about 25 736.

A result is flagged as hard when the double lies within 4 double ulps of
a float rounding midpoint. Beyond π/4, where the FPU reduces the argument
by its 66-bit π, it also counts as hard within the larger of 2^-62 and
|x| / 2^64.

For each hard input, three values were compared with libm's:

- the exact value, to 160 digits;
- the argument reduced by π rounded to 66 bits, then rounded to 64 bits
  (a model of the FPU);
- glibc 2.36's double. glibc 2.36 is the host libm of the harness's
  QEMU 7.2, which imports `sin`, `sincos` and `tan`.

Results:

- Exactly 19 inputs a sign are hard.
  - `cos` at `0x39800000`, `0x3a544395`, `0x3c107fe6`, `0x42378db8`,
    `0x424790ce`, `0x44e975aa`, `0x4623ae90`, `0x46408b95`, `0x46e7d9a7`
    and `0x46f85a22`.
  - `sin` at `0x3dcf5597`, `0x3ef3830f`, `0x42d44528`, `0x4371ade3`,
    `0x45a8abb3`, `0x46199998`, `0x467bb859`, `0x46a48a3d` and
    `0x46e22545`.
- For all 19, glibc's double is bit-identical to libm's.
- 18 round to libm's float in every form, and a test pins them.
  `0x4623ae90` is the angle of facings ±13338. It is the only facing
  angle among the hard inputs.
- `sin` at `0x46199998` (about 9830.4) is the exception. libm's double
  lies exactly on the midpoint and rounds to `0xbeb1fa5e`. The exact value
  and the FPU model give `0xbeb1fa5d`. No 16-bit facing or arc tangent,
  and no direction in 0 to 8, is that angle, so it is recorded rather than
  special-cased.

So wherever the result is rounded to a float, the port's value is the
FPU's for every facing word, every arc tangent and every direction in 0
to 8.

A direction that is a stored float is not bounded by the game. Examples
are `head::placement`'s heading, read from a saved person, and the
stop-walk's raw animator direction. A heading of about 12510.45 eighths
meets `0x46199998`, and one past about 41 700 eighths (32 768 radians)
leaves the checked range. Both cases are recorded as unverified rather
than modelled.

**The oracle.** QEMU 7.2 computes `FSIN` / `FCOS` through host doubles,
so it shows libm's value, not the FPU's. At `0x46199998` it would
disagree with hardware. The check above rests on the exact value and the
reduction model, not on the oracle.

`sims-sim`'s `head.rs` module doc, which repeated the 64-bit claim for the
runtime, now says the same.

**Signed zeros and NaN.** New tests check that `sin(−0)` is −0 and
`cos(±0)` is 1. They check FPATAN's zero table: atan2(−0, +0) is −0,
atan2(+0, −0) is π and atan2(−0, −0) is −π. They also check that ±∞ and
NaN give NaN.

## Residuals

- **`sims_people::lot::view::split_light`** still chooses its test by
  triangle parity. It differs from 1.91 only for a lost-diagonal cell,
  which no shipped content has. That file is outside this entry's scope.
- **`Ext::atan2`** takes two float inputs (2^64 pairs), so it cannot be
  enumerated. Whether a game input's angle lies within about 2^-52 of a
  float rounding midpoint stays **unverified**. The harness's QEMU computes
  `FPATAN` in soft-float extended precision, so the oracle shows the FPU's
  value, not libm's.
- **Unrounded uses** hold 53 of the FPU's 64 bits, which is unverified at
  rounding boundaries:
  - the inline `FSIN` / `FCOS` / `FPATAN` results that stay in the
    register: `sims-vm`'s `turns.rs` and `animator.rs` sine, `sims-sim`'s
    `head.rs` arc tangent and added turn;
  - `0x5906e9`'s quotient.
- **`sin` at `0x46199998`** rounds one float below the FPU. No facing,
  arc tangent or direction in 0 to 8 reaches it. An unbounded saved
  heading (about 12510.45 eighths) could, and one past about 41 700
  eighths leaves the checked range: both are unverified.
- **|x| ≥ 2^63** is not modelled. Above that the runtime reduces by the
  rounded 2π and inline code leaves the operand, while libm reduces
  exactly. No caller gets near it.
- **`Depth::point` above level 1** for build-preview roof and corner
  vertices is not traced against `0x5922d2`.
- **Bits `0x40` / `0x80`** as the lowest bit of a wall record would read
  past their turn's row of `0x6f4670`. `view_segments` drops them, and no
  record has them.
