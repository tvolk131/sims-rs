# sims-sim: the fresh lot's lawn generator (0x47b55c)

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-sim/src/grass.rs`: `DEFAULT_GRASS_SEED`,
    `World::generate_grass`, and the private passes `generate` and
    `refine`. `grow_grass` and the loaded house's grass are unchanged.
  - tests: `grass.rs` unit tests, and
    `tests/integration/grass.rs::default_lawn_is_the_installed_lots_grass`
    (needs `SIMS_INSTALL`)
- **Follows:** `docs/legacy-mining-audit.md` item 20 ("Fresh-lot grass
  generator") and its `native_grass` table row

Everything here was read from the 1.91 image (`sims-image-00400000.bin`,
base `0x400000`), from the disassembly only. The installed houses then
confirmed it bit for bit (section 5). No save or wire format changes:
`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.

## 1. The generator

`0x47b55c` is an architecture method (`this` in `ecx`, one argument, the
seed; `ret 4`). It:

1. saves the active random state. `0x46f447` reads the program-wide
   word `0x6e54ac`.
2. sets that state to the seed, or to `0x1de48a` when the seed is 0
   (`0x47b567..0x47b575`; `0x46f44d` writes `0x6e54ac`).
3. calls `0x47bc66(grass, 16, −32, 160)` on the grass array (Arry 6,
   architecture `+0x1c`).
4. calls `0x47bcce(grass, step, amplitude)` four times, for (8, 80),
   (4, 40), (2, 20) and (1, 10) (`0x47b58b..0x47b5b6`).
5. puts the saved state back (`0x47b5bf`).
6. calls `0x431599` to copy the grass into the target grass (Arry 7,
   architecture `+0x20`).

The draw is `0x46f457`, the game's generator: `state × 0x41c64e6d +
0x3039`, giving bits 16 to 47 of the 64-bit product. That is
`sims_core::GameRng::next_u32`, not the C library's `rand`. Steps 1 and 5
mean the generator moves no stream. The lawn depends only on the seed
and, for some shapes, on the array's old bytes ("Prior contents"
below). The port draws from a local `GameRng::from_state(seed)` and
leaves `lot_rng`, `global_rng` and `crt_rng` alone. A test pins this.

### The grid pass (`0x47bc66`)

The array object keeps its height at `+0x4`, its width at `+0x8`, its
column pointers at `+0xc` and its cell size at `+0x1c`. Both loops run
to the width, column outer and row inner, each stepping by 16 after a
`size > 0` guard. Each cell visited gets the next draw modulo 160
(unsigned `div`), plus −32 (sign-extended), clamped to −128..127 and
stored as a byte. The range is −32..127, so the clamp never fires here.

### The refining pass (`0x47bcce`)

Both loops step by `step` to the width, column outer and row inner. With
`2s` = twice the step (signed `idiv`):

- column and row both multiples of `2s`: skipped, with no draw;
- column a multiple, row not: the average of (column, row ± step);
- row a multiple, column not: the average of (column ± step, row);
- neither: the average of the four diagonal cells at ± step.

The cells are read as signed bytes through `0x47cb28`, which wraps the
column by the width and the row by the height (add/sub loops, the same
as `rem_euclid`). The sum is divided by 2 or 4 with `cdq`/`sar` and
`idiv`, which round toward zero (Rust's `/`). Only after the average is
the noise drawn: the draw modulo the amplitude (unsigned), less half the
amplitude. The sum is clamped to −128..127 and stored. Tests pin the
rounding (−3/2 = −1, −3/4 = 0), the wrap, the clamp at both ends, and
one draw per visited cell, column by column (at step 1, rows 1 and 3 of
column 0 draw before row 0 of column 1).

### Prior contents

A pass never reads a cell it writes. An unwrapped read is at a column
and row that are multiples of `2s`, which the pass skips. A wrapped read
lands on a cell whose index is not an odd multiple of the step (the
width or height would have to be an odd multiple of the step, and then
the read lands on an even one), so the pass does not write it either.
So its averages do not depend on the order it writes in. Its draws still do: the noise goes to the cells column by
column, and swapping the loops would give each cell another draw.

In a square array whose width is a multiple of 16, the passes before
wrote every cell a pass reads, wrapped or not, so the array's old
contents do not matter. Otherwise a wrapped read can land on a cell no
pass has written (width 12: step 8 at row 8 reads row 16, which wraps to
row 4), and then the old byte counts. The port therefore generates in
place over the existing array, as the original does. A test shows width
12 depends on the old contents and widths 16 and 32 do not.

### The copy (`0x431599`)

`0x431599` copies only if the source exists, the two arrays have equal
cell size, width and height, and width × height × cell size > 0. It then
copies the whole block (`0x41fffd`). Otherwise the target is left as it
was. The port does the same: a target of another shape is not copied,
and a test pins it. It also requires the target's byte length to match,
which the original's single allocation implies.

## 2. The callers

- **The architecture's resize** `0x4778fc` (one argument, the size;
  called from `0x415e36` and `0x477867`) returns at once when the size
  is the one it has (`0x47790f..0x477918`). Otherwise it stores the new
  size at `+0x10` (`0x477926`). When the array at `+0x14` is missing,
  or the new size is past that array's width, it makes every array
  again, 64 wide
  (`0x477c08..`, `push 0x40`; grass `+0x1c` at `0x477c87`, target `+0x20`
  at `0x477cb1`). Otherwise it keeps every array, the grass
  included, whatever the grass's own width: growing goes straight to
  the generator (`0x47793a` to `0x477f6d`), and shrinking first runs
  other work (`0x477940..0x477c03`, not read for this ADR) and then
  jumps there (`0x477c03`). The rebuild reaches it after a call to
  `0x478950` (`0x477f66`). Every path then generates with seed 0 (`0x477f70`, `ebx` = 0) over the arrays it has,
  new or kept, and stores the size again (`0x477f7d`). The lawn's size
  is the arrays' width, not the lot's.
- **The architecture loader**, for a house older than version `0x11`,
  generates with seed 0 instead of reading Arry 6 and 7
  (`0x47887d..0x4788ae`). The port's `read_arrays` refuses houses older
  than 53, so that path cannot be reached here.

No create or resize path is ported yet, so `generate_grass` has no
caller outside the tests. Wiring it into a future fresh-lot or resize
path is a residual (section 6).

## 3. The port's shape rules

The original's loops run the rows to the width as well as the columns.
The arrays the resize makes are square, but the loader takes saved
arrays of any shape. The port follows the original wherever it stays in
bounds:

- An array taller than it is wide is generated as the original does:
  only rows 0 to width − 1 are written, and a read wraps by the height,
  so it can read rows below the width, which keep their old bytes. A
  test pins this for 16 × 32.
- An array wider than it is tall would make the original write past the
  end of a column into the next one, or past the block. The port refuses
  it. This is a deliberate restriction, not 1.91 behaviour.

So `generate_grass` refuses, with the lot unchanged, when:

- the grass array is missing, wider than it is tall, not one byte per
  cell, or not width × height bytes long (the product is checked, so
  dimensions that overflow are refused, not wrapped);
- the target grass array is missing.

The lot's `size` is not used. The generator uses the array's width, as
the original does.

## 4. Pinned values

The default lawn (64 × 64, seed 0) has the FNV-1a digest
`0xc562147c7664c5ea`. Its first column starts −8, −6, −11, −17, −13, −9,
−12, −9, and it runs from −39 to 123. The first value is the seed's
first draw modulo 160, less 32. The tests also pin seed 1 at 64, and
seed 0 at widths 32, 16, 20, 12 and 1. Width 1 keeps only the first
draw.

## 5. The installed houses (bit-for-bit result)

`default_lawn_is_the_installed_lots_grass` reads Arry 6 and 7 from every
`Houses/HouseNN.iff` under `SIMS_INSTALL`. It checked all of `UserData`,
`UserData2` … `UserData8` and `TemplateUserData` (9 directories, 81
houses each). Every saved array is 64 × 64 with one-byte cells. The
result is the same in all 9 directories:

- **15 houses** (50–56, 59, 62, 65, 69, 72, 78, 79, 80) save both their
  grass and their target grass equal to the default lawn, all 4,096
  bytes.
- **5 houses** (60, 64, 66, 68, 76) save the default lawn as their
  target grass only. Their grass differs in 15 to 227 cells, a lawn worn
  after it was made. The target is what it grows back to.
- No house has its grass equal to the lawn without its target.
- The other 61 do not match. The houses below 12 share 27 to 58
  bytes with it, which is chance.

So 20 shipped lots got their lawn from this generator with the default
seed, and 15 of them still hold its output exactly. The test pins the 9
directory names, both house lists and the 61 others in each directory.
It runs only when `SIMS_INSTALL` is set.

## 6. Residuals

- No caller: wire `generate_grass(0)` into a fresh-lot or resize path
  when one is ported (`0x4778fc`, from `0x415e36` and `0x477867`),
  including its early return on an unchanged size and its reuse of
  arrays wide enough for the new size.
- The loader's version < `0x11` path stays unreachable while
  `read_arrays` refuses houses older than 53.
- The rest of the resize is outside this ADR: rebuilding the other
  arrays, the shrink work before the generator, and the call to
  `0x407704` and the second size store after it
  (`0x477f75..0x477f7d`).
