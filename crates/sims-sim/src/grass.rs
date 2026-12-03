//! The lawn's growth: the grass array (Arry 6) grows toward the target
//! grass array (Arry 7).
//!
//! The architecture loader keeps the two arrays (0x478599: Arry 6 at
//! architecture +0x1c, Arry 7 at +0x20). When the time of day changes, the
//! simulator sends signal 0xf8, and the architecture's handler (0x47b22a,
//! case 0xf8 at 0x47b2e0) grows the grass by 5 when global 36 is not 0
//! (0x47b3c8). That sweep:
//!
//! 1. The step is the argument times 4: 20.
//! 2. For y from 1 to size − 2, and in it x from 1 to size − 2, where size
//!    is the lot's size (architecture +0x10, which the lot's resize
//!    0x415e36 sets): the grass g and target t of tile (x, y), both signed
//!    bytes.
//! 3. When g < t and any diagonal neighbour has grass equal to its target
//!    (0x47b4fe, directions 4 to 7 of the table at 0x6e486c: (−1, −1),
//!    (1, 1), (1, −1), (−1, 1)), the tile's grass becomes g + 20, or t if
//!    that is more. The array is changed in place, so a tile grown earlier
//!    in the sweep counts for the tiles after it.
//! 4. It then sends signal 0x83, and the handler sends 0x86 and 0x83 after
//!    it, which the interface's panels (0x4c3ea5, a refresh flag on 0x86)
//!    and the house viewer (0x4a82db, a redraw on 0x83) take.
//!
//! A new lot's lawn is generated ([`World::generate_grass`], 0x47b55c).
//! The architecture's resize (0x4778fc, called from 0x415e36 and 0x477867)
//! returns at once when the size does not change. Otherwise it stores the
//! new size (0x477926) and, when the array at +0x14 is missing or the size
//! is past that array's width, makes them all again, 64 wide (0x477c08..);
//! otherwise it keeps them all, the grass included. It then
//! generates the lawn with the default seed (0x477f70) over the arrays it
//! has, new or kept. The architecture loader does the same for a house
//! older than version 0x11, which has no saved grass (0x4788ae); the port
//! loads no house older than 53. The generator:
//!
//! 1. Saves the active random state (0x6e54ac, through 0x46f447) and sets
//!    it to the seed, or to [`DEFAULT_GRASS_SEED`] for a seed of 0
//!    (0x47b567..0x47b575).
//! 2. Fills every 16th column and row of the grass array (0x47bc66, with
//!    step 16, offset −32 and range 160): column by column, and in each
//!    column row by row, each cell gets the next draw (0x46f457) modulo
//!    160, less 32, clamped to a signed byte.
//! 3. Refines it four times (0x47bcce, steps and amplitudes 8 and 80, 4
//!    and 40, 2 and 20, 1 and 10): for each column and row that are
//!    multiples of the step, in the same order, but not both of twice the
//!    step, the cell becomes the average of two or four cells one step
//!    away, plus noise:
//!    - column a multiple of twice the step: the cells above and below;
//!    - row a multiple of twice the step: the cells left and right;
//!    - neither: the four diagonal cells.
//!
//!    The average divides the signed bytes' sum by 2 or 4, rounding toward
//!    zero. The noise is the next draw modulo the amplitude, less half the
//!    amplitude. The sum is clamped to a signed byte. A cell one step past
//!    an edge is read from the other side (0x47cb28 wraps the column by
//!    the width and the row by the height).
//! 4. Puts the saved random state back (0x47b5bf), so no stream draws.
//! 5. Copies the grass into the target grass when the two arrays have the
//!    same width, height and cell size (0x431599), so the new lawn is
//!    full grown.
//!
//! Both loops, columns and rows, run to the array's width (architecture
//! array +0x8), so in a square array every cell is written, and in one
//! taller than it is wide only rows 0 to width − 1 are. A refining
//! pass never reads a cell it writes (a read is at a multiple of twice
//! its step, which it skips, or wraps onto a cell it skips or does not visit), so
//! its averages do not depend on the order it writes in; its
//! draws still go to the cells column by column. When the array is square
//! and its width a multiple of 16, an earlier pass wrote every cell a pass
//! reads, wrapped or not, so what the array held before does not matter.
//! Otherwise a read can wrap onto a cell no pass has written, and then the
//! old value counts.

use crate::World;
use sims_core::GameRng;

/// The grass array and the target grass array.
pub const GRASS: u16 = 6;
pub const TARGET_GRASS: u16 = 7;

/// The seed the lawn's generator uses when it is given 0 (0x47b56f).
pub const DEFAULT_GRASS_SEED: u32 = 0x1de48a;

/// The generator's first pass (0x47b57a..0x47b586): every 16th cell gets a
/// draw modulo 160, less 32.
const GRID_STEP: usize = 16;
const GRID_RANGE: u32 = 160;
const GRID_OFFSET: i32 = -32;

/// The generator's refining passes (0x47b58b..0x47b5b6): step and
/// amplitude.
const REFINES: [(usize, u32); 4] = [(8, 80), (4, 40), (2, 20), (1, 10)];

/// The diagonal directions the sweep checks (the table at 0x6e486c,
/// entries 4 to 7).
const DIAGONALS: [(isize, isize); 4] = [(-1, -1), (1, 1), (1, -1), (-1, 1)];

impl World {
    /// Generates a new lawn (0x47b55c; see the module's documentation)
    /// from `seed`, or from [`DEFAULT_GRASS_SEED`] when `seed` is 0, and
    /// copies it into the target grass when that array has the grass
    /// array's shape (0x431599). The lot's random streams do not move.
    ///
    /// The grass array must have one-byte cells and be no wider than it
    /// is tall: the original's loops run its rows to the width too, and
    /// past the height they would write outside the column. A lot whose
    /// grass array is not, or that has no grass or target grass array, is
    /// an error, and the lot is unchanged.
    pub fn generate_grass(&mut self, seed: u32) -> Result<(), String> {
        let shaped = |id| {
            self.arrays.get(&id).is_some_and(|array| {
                array.stride == 1
                    && array.width <= array.height
                    && array.width.checked_mul(array.height) == Some(array.data.len())
            })
        };
        if !shaped(GRASS) || !self.arrays.contains_key(&TARGET_GRASS) {
            return Err(format!(
                "a lawn is generated (0x47b55c), and the lot has no grass array of one-byte \
                 cells no wider than it is tall (Arry {GRASS}) or no target grass array \
                 (Arry {TARGET_GRASS})"
            ));
        }
        let grass = self.arrays.get_mut(&GRASS).expect("checked above");
        let seed = if seed == 0 { DEFAULT_GRASS_SEED } else { seed };
        let random = &mut GameRng::from_state(seed);
        generate(&mut grass.data, grass.width, grass.height, random);
        let grass = self.arrays[&GRASS].clone();
        let target = self.arrays.get_mut(&TARGET_GRASS).expect("checked above");
        // 0x431599 copies only between arrays of one shape, and not an
        // empty one.
        if (target.width, target.height, target.stride) == (grass.width, grass.height, 1)
            && !grass.data.is_empty()
            && target.data.len() == grass.data.len()
        {
            target.data.copy_from_slice(&grass.data);
        }
        Ok(())
    }

    /// Grows the lawn by `amount` (0x47b3c8; see the module's
    /// documentation): each tile inside the lot's border whose grass is
    /// below its target and that has a diagonal neighbour at its target
    /// grows by 4 × `amount`, up to the target.
    ///
    /// The original's lot always has both arrays, as wide as the lot. A
    /// lot here without them, or with arrays that do not hold the lot's
    /// size in one-byte cells, is an error, and the lot is unchanged.
    pub fn grow_grass(&mut self, amount: i32) -> Result<(), String> {
        let size = usize::try_from(self.size).unwrap_or(0);
        let fits = |id| match self.arrays.get(&id) {
            Some(array) => {
                array.stride == 1
                    && array.width >= size
                    && array.height >= size
                    && array.data.len() == array.width * array.height
            }
            None => false,
        };
        if !fits(GRASS) || !fits(TARGET_GRASS) {
            return Err(format!(
                "the lawn grows (0x47b3c8), and the lot has no grass and target grass arrays \
                 (Arry {GRASS} and {TARGET_GRASS}) of its size, {size}"
            ));
        }
        let target = self.arrays[&TARGET_GRASS].clone();
        let grass = self.arrays.get_mut(&GRASS).expect("checked above");
        let height = grass.height;
        let target_height = target.height;
        let at = |data: &[u8], height: usize, x: usize, y: usize| data[x * height + y] as i8;
        let step = amount.wrapping_mul(4);
        for y in 1..size.saturating_sub(1) {
            for x in 1..size.saturating_sub(1) {
                let g = at(&grass.data, height, x, y);
                let t = at(&target.data, target_height, x, y);
                if g >= t {
                    continue;
                }
                let grown = DIAGONALS.iter().any(|&(dx, dy)| {
                    let (nx, ny) = (x.wrapping_add_signed(dx), y.wrapping_add_signed(dy));
                    at(&grass.data, height, nx, ny) == at(&target.data, target_height, nx, ny)
                });
                if grown {
                    // The original adds in 32 bits, which wrap.
                    let next = i32::from(g).wrapping_add(step).min(i32::from(t));
                    grass.data[x * height + y] = next as i8 as u8;
                }
            }
        }
        Ok(())
    }
}

/// The generator's passes (0x47bc66, then 0x47bcce four times) over a
/// `width` by `height` array of signed bytes, column by column, `width`
/// no more than `height`.
fn generate(data: &mut [u8], width: usize, height: usize, random: &mut GameRng) {
    for column in (0..width).step_by(GRID_STEP) {
        for row in (0..width).step_by(GRID_STEP) {
            let value = (random.next_u32() % GRID_RANGE) as i32 + GRID_OFFSET;
            data[column * height + row] = value.clamp(-128, 127) as i8 as u8;
        }
    }
    for (step, amplitude) in REFINES {
        refine(data, (width, height), step, amplitude, random);
    }
}

/// One refining pass (0x47bcce) over a `(width, height)` array. Both loops
/// run to the width.
fn refine(
    data: &mut [u8],
    (width, height): (usize, usize),
    step: usize,
    amplitude: u32,
    random: &mut GameRng,
) {
    // 0x47cb28: the column wraps by the width, the row by the height.
    let at = |data: &[u8], column: usize, row: usize, dx: isize, dy: isize| {
        let column = (column as isize + dx).rem_euclid(width as isize) as usize;
        let row = (row as isize + dy).rem_euclid(height as isize) as usize;
        i32::from(data[column * height + row] as i8)
    };
    let s = step as isize;
    for column in (0..width).step_by(step) {
        for row in (0..width).step_by(step) {
            let column_even = column % (2 * step) == 0;
            let row_even = row % (2 * step) == 0;
            let average = match (column_even, row_even) {
                (true, true) => continue,
                (true, false) => (at(data, column, row, 0, -s) + at(data, column, row, 0, s)) / 2,
                (false, true) => (at(data, column, row, -s, 0) + at(data, column, row, s, 0)) / 2,
                (false, false) => {
                    (at(data, column, row, -s, -s)
                        + at(data, column, row, s, -s)
                        + at(data, column, row, -s, s)
                        + at(data, column, row, s, s))
                        / 4
                }
            };
            let noise = (random.next_u32() % amplitude) as i32 - (amplitude / 2) as i32;
            data[column * height + row] = (average + noise).clamp(-128, 127) as i8 as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sims_formats::lot::Array;

    fn array(size: usize, cells: &[((usize, usize), i8)], fill: i8) -> Array {
        let mut data = vec![fill as u8; size * size];
        for &((x, y), value) in cells {
            data[x * size + y] = value as u8;
        }
        Array {
            width: size,
            height: size,
            stride: 1,
            encoding: 0,
            data,
        }
    }

    fn lot(size: usize, grass: Array, target: Array) -> World {
        let mut world = World::empty();
        world.size = size as i16;
        world.arrays.insert(GRASS, grass);
        world.arrays.insert(TARGET_GRASS, target);
        world
    }

    fn cell(world: &World, x: usize, y: usize) -> i8 {
        let array = &world.arrays[&GRASS];
        array.data[x * array.height + y] as i8
    }

    /// FNV-1a over a lawn's cells.
    fn digest(data: &[u8]) -> u64 {
        data.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    /// A lot with a `size`-square grass and target grass, both `fill`,
    /// given a lawn from `seed`.
    fn generated(size: usize, seed: u32, fill: i8) -> World {
        let mut world = lot(size, array(size, &[], fill), array(size, &[], fill));
        world.generate_grass(seed).unwrap();
        world
    }

    #[test]
    fn the_default_lawn_is_pinned_and_copied_into_the_target() {
        let world = generated(64, 0, 0);
        let grass = &world.arrays[&GRASS];
        assert_eq!(digest(&grass.data), 0xc562_147c_7664_c5ea);
        // The first cell is the seed's first draw modulo 160, less 32.
        let first = GameRng::from_state(DEFAULT_GRASS_SEED).next_u32() % 160;
        assert_eq!(first as i32 - 32, -8);
        let column: Vec<i8> = grass.data[..8].iter().map(|&b| b as i8).collect();
        assert_eq!(column, [-8, -6, -11, -17, -13, -9, -12, -9]);
        let low = grass.data.iter().map(|&b| b as i8).min();
        let high = grass.data.iter().map(|&b| b as i8).max();
        assert_eq!((low, high), (Some(-39), Some(123)));
        assert_eq!(world.arrays[&TARGET_GRASS].data, grass.data);
        // Seed 0 is the default seed, and the lawn depends on nothing else.
        let seeded = generated(64, DEFAULT_GRASS_SEED, 50);
        assert_eq!(seeded.arrays[&GRASS].data, grass.data);
        assert_eq!(generated(64, 0, -100).arrays[&GRASS].data, grass.data);
    }

    #[test]
    fn other_seeds_and_sizes_are_pinned() {
        for (size, seed, pinned) in [
            (64, 1, 0x5760_f4fb_1042_27b9),
            (32, 0, 0x8893_2704_6168_002e),
            (16, 0, 0x7862_1124_ef81_3ea4),
            (20, 0, 0x0caf_4fd0_0fb8_8342),
            (12, 0, 0x8eb2_c236_ef0e_123b),
            (1, 0, 0xaf64_754c_8602_f087),
        ] {
            let world = generated(size, seed, 0);
            assert_eq!(digest(&world.arrays[&GRASS].data), pinned, "{size} {seed}");
            assert_eq!(world.arrays[&TARGET_GRASS].data, world.arrays[&GRASS].data);
        }
        // One cell: the first draw only; no refining pass reaches it.
        assert_eq!(cell(&generated(1, 0, 0), 0, 0), -8);
    }

    #[test]
    fn a_width_off_sixteen_can_read_old_cells() {
        // Width 12: step 8 at row 8 wraps to row 4, which no pass wrote yet.
        let zero = generated(12, 0, 0);
        let fifty = generated(12, 0, 50);
        assert_eq!(digest(&fifty.arrays[&GRASS].data), 0x37d8_0aaf_8813_0f35);
        assert_ne!(zero.arrays[&GRASS].data, fifty.arrays[&GRASS].data);
        // Width 16 and 32 never do.
        for size in [16, 32] {
            assert_eq!(
                generated(size, 0, 0).arrays[&GRASS].data,
                generated(size, 0, 50).arrays[&GRASS].data
            );
        }
    }

    #[test]
    fn a_tall_lawn_is_generated_in_its_top_rows_and_wraps_by_its_height() {
        // 16 wide, 32 tall: the loops run rows 0 to 15 only, and the
        // step-8 pass at row 8 reads row 16, which no pass writes.
        let tall = |fill: i8| {
            let mut grass = array(32, &[], fill);
            (grass.width, grass.height) = (16, 32);
            grass.data.truncate(16 * 32);
            let mut world = lot(16, grass.clone(), grass);
            world.generate_grass(0).unwrap();
            world.arrays[&GRASS].data.clone()
        };
        let (zero, fifty) = (tall(0), tall(50));
        for column in 0..16 {
            for row in 16..32 {
                assert_eq!(zero[column * 32 + row], 0, "({column}, {row})");
                assert_eq!(fifty[column * 32 + row], 50, "({column}, {row})");
            }
        }
        assert_ne!(zero, fifty);
        // (0, 8) averages rows 0 and 16: the old byte, not row 0 again,
        // as wrapping by the width would read.
        assert_eq!([zero[8] as i8, fifty[8] as i8], [1, 26]);
        // Its first draw is the square lawn's.
        assert_eq!(zero[0] as i8, -8);
    }

    #[test]
    fn a_refining_pass_draws_column_by_column() {
        // In a 4 by 4 array of zeros at step 1, column 0 draws for rows 1
        // and 3 before (1, 0) draws; rows first would give (1, 0) the
        // second draw.
        let mut random = GameRng::from_state(3);
        let mut expected = random;
        let mut data = vec![0u8; 16];
        refine(&mut data, (4, 4), 1, 80, &mut random);
        let draws: Vec<i32> = (0..3)
            .map(|_| (expected.next_u32() % 80) as i32 - 40)
            .collect();
        assert_ne!(draws[1], draws[2]);
        let cell = |index: usize| i32::from(data[index] as i8);
        assert_eq!([cell(1), cell(3), cell(4)], [draws[0], draws[1], draws[2]]);
    }

    #[test]
    fn averages_round_toward_zero_and_sums_are_clamped() {
        // Amplitude 1 draws but adds no noise. (0, 1) averages −3 and 0 to
        // −1, not −2; (1, 1) averages −3, 0, 0 and 0 to 0, not −1.
        let mut data = vec![0u8; 16];
        data[0] = -3i8 as u8;
        refine(&mut data, (4, 4), 1, 1, &mut GameRng::from_state(1));
        assert_eq!(data[1] as i8, -1);
        assert_eq!(data[4 + 1] as i8, 0);
        // Wrapping: (3, 3)'s diagonals are (2, 2), (0, 2), (2, 0), (0, 0).
        let mut data = vec![0u8; 16];
        data[0] = -100i8 as u8;
        data[2 * 4 + 2] = -100i8 as u8;
        refine(&mut data, (4, 4), 1, 1, &mut GameRng::from_state(1));
        assert_eq!(data[3 * 4 + 3] as i8, -50);
        // Noise past a signed byte's ends is clamped.
        for (fill, end) in [(127i8, 127i8), (-128, -128)] {
            let mut random = GameRng::from_state(7);
            let mut expected = random;
            let mut data = vec![fill as u8; 4];
            refine(&mut data, (2, 2), 1, 80, &mut random);
            // (0, 1), (1, 0) and (1, 1) each draw once, in that order.
            for index in [1, 2, 3] {
                let noise = (expected.next_u32() % 80) as i32 - 40;
                let value = (i32::from(fill) + noise).clamp(-128, 127) as i8;
                assert_eq!(data[index] as i8, value);
            }
            assert_eq!(random, expected);
            assert!(data.contains(&(end as u8)), "{fill}");
        }
    }

    #[test]
    fn generation_leaves_the_lot_streams_alone() {
        let mut world = lot(64, array(64, &[], 0), array(64, &[], 0));
        world.lot_rng = GameRng::from_state(11);
        world.global_rng = GameRng::from_state(12);
        world.crt_rng.next_u15();
        let (lot_rng, global_rng, crt_rng) = (world.lot_rng, world.global_rng, world.crt_rng);
        world.generate_grass(0).unwrap();
        assert_eq!(world.lot_rng, lot_rng);
        assert_eq!(world.global_rng, global_rng);
        assert_eq!(world.crt_rng, crt_rng);
    }

    #[test]
    fn a_target_of_another_shape_is_not_copied() {
        // 32 by 128 has the lawn's 4,096 bytes but not its shape.
        let mut long = array(64, &[], 9);
        (long.width, long.height) = (32, 128);
        let mut world = lot(64, array(64, &[], 0), long.clone());
        world.generate_grass(0).unwrap();
        assert_eq!(digest(&world.arrays[&GRASS].data), 0xc562_147c_7664_c5ea);
        assert_eq!(world.arrays[&TARGET_GRASS], long);
        // Nor is one of another cell size.
        let mut wide = array(64, &[], 9);
        wide.stride = 2;
        wide.data.resize(2 * 64 * 64, 9);
        let mut world = lot(64, array(64, &[], 0), wide.clone());
        world.generate_grass(0).unwrap();
        assert_eq!(world.arrays[&TARGET_GRASS], wide);
        // Nor is an empty lawn, which is still generated.
        let mut world = lot(0, array(0, &[], 0), array(0, &[], 0));
        world.generate_grass(0).unwrap();
        assert!(world.arrays[&GRASS].data.is_empty());
    }

    #[test]
    fn a_lot_without_a_byte_lawn_no_wider_than_tall_is_refused_unchanged() {
        let mut flat = array(4, &[], 1);
        flat.height = 2;
        flat.data.truncate(8);
        let mut wide = array(4, &[], 1);
        wide.stride = 2;
        wide.data.resize(32, 1);
        let mut short = array(4, &[], 1);
        short.data.pop();
        // Dimensions whose product overflows are refused, not multiplied.
        let mut huge = array(0, &[], 1);
        (huge.width, huge.height) = (usize::MAX / 2 + 1, usize::MAX / 2 + 1);
        for grass in [flat, wide, short, huge] {
            let mut world = lot(4, grass.clone(), array(4, &[], 2));
            assert!(world.generate_grass(0).is_err());
            assert_eq!(world.arrays[&GRASS], grass);
            assert_eq!(world.arrays[&TARGET_GRASS], array(4, &[], 2));
        }
        let mut world = lot(4, array(4, &[], 1), array(4, &[], 2));
        world.arrays.remove(&TARGET_GRASS);
        assert!(world.generate_grass(0).is_err());
        assert_eq!(world.arrays[&GRASS], array(4, &[], 1));
        world.arrays.remove(&GRASS);
        assert!(world.generate_grass(0).is_err());
    }

    #[test]
    fn a_worn_generated_lawn_grows_back_to_its_target() {
        let mut world = generated(64, 0, 0);
        world.size = 64;
        let target = world.arrays[&TARGET_GRASS].data.clone();
        // A full lawn does not grow.
        world.grow_grass(5).unwrap();
        assert_eq!(world.arrays[&GRASS].data, target);
        // Wear one tile down; a diagonal neighbour is full, so it grows by
        // 20, up to its target.
        let worn = i32::from(target[10 * 64 + 10] as i8) - 30;
        let worn = worn.max(-128) as i8;
        world.arrays.get_mut(&GRASS).unwrap().data[10 * 64 + 10] = worn as u8;
        world.grow_grass(5).unwrap();
        let grown = (i32::from(worn) + 20).min(i32::from(target[10 * 64 + 10] as i8));
        assert_eq!(i32::from(cell(&world, 10, 10)), grown);
        world.grow_grass(5).unwrap();
        assert_eq!(world.arrays[&GRASS].data, target);
    }

    #[test]
    fn a_tile_grows_from_a_diagonal_neighbour_at_its_target_up_to_its_own() {
        // Target 100 everywhere; grass 0 except a full tile at (1, 1).
        let mut world = lot(6, array(6, &[((1, 1), 100)], 0), array(6, &[], 100));
        world.grow_grass(5).unwrap();
        // (2, 2) is the full tile's diagonal neighbour and grows by 20.
        assert_eq!(cell(&world, 2, 2), 20);
        // (2, 1) is only beside it, not diagonal, and does not grow.
        assert_eq!(cell(&world, 2, 1), 0);
        // (3, 3) neighbours (2, 2) only after it grew, and 20 is not its
        // target, so it does not grow.
        assert_eq!(cell(&world, 3, 3), 0);

        // Near the target a tile stops at it.
        let mut world = lot(
            6,
            array(6, &[((1, 1), 50), ((2, 2), 40)], 0),
            array(6, &[((1, 1), 50), ((2, 2), 50)], 100),
        );
        world.grow_grass(5).unwrap();
        assert_eq!(cell(&world, 2, 2), 50);
    }

    #[test]
    fn the_sweep_runs_in_place_column_by_column_inside_the_border() {
        // Target 20 everywhere, grass 0 except (1, 1) at its target. The
        // sweep goes along x for each y, so (2, 2) grows on row 2 and
        // reaches its target in time for (3, 3) on row 3, then (4, 4).
        let mut world = lot(6, array(6, &[((1, 1), 20)], 0), array(6, &[], 20));
        world.grow_grass(5).unwrap();
        assert_eq!(cell(&world, 2, 2), 20);
        assert_eq!(cell(&world, 3, 3), 20);
        assert_eq!(cell(&world, 4, 4), 20);
        // (1, 2)'s diagonals are (0, 1), (2, 3), (2, 1) and (0, 3): none
        // is at its target when the sweep reaches it, and (2, 3) grows
        // only later, so it stays.
        assert_eq!(cell(&world, 1, 2), 0);
        // The sweep goes along x within each y. (1, 3)'s diagonal (2, 2)
        // grew on row 2, before it; (3, 1)'s did not grow until after it,
        // on row 2. With the loops the other way round these swap.
        assert_eq!(cell(&world, 1, 3), 20);
        assert_eq!(cell(&world, 3, 1), 0);
        // The border stays as it was.
        assert_eq!(cell(&world, 0, 0), 0);
        assert_eq!(cell(&world, 5, 5), 0);
    }

    #[test]
    fn the_bytes_are_signed_and_the_addition_wraps() {
        // Grass −100 below a target of −50 grows by 20; a grass of 100
        // is above a target of −1 (0xff), so it does not grow.
        let mut world = lot(
            6,
            array(6, &[((1, 1), -50), ((3, 3), 100)], -100),
            array(6, &[((3, 3), -1)], -50),
        );
        world.grow_grass(5).unwrap();
        assert_eq!(cell(&world, 2, 2), -80);
        assert_eq!(cell(&world, 3, 3), 100);
        // An amount whose step wraps past i32::MAX gives the wrapped sum.
        let mut world = lot(
            6,
            array(6, &[((1, 1), 120), ((2, 2), 100)], 0),
            array(6, &[], 120),
        );
        world.grow_grass(536_870_911).unwrap();
        assert_eq!(cell(&world, 2, 2), 96);
    }

    #[test]
    fn the_sweep_stays_inside_the_lots_size_and_needs_both_arrays() {
        // A 64-wide array on a lot of size 4 sweeps only (1..3, 1..3).
        let mut world = lot(4, array(64, &[((1, 1), 20)], 0), array(64, &[], 20));
        world.grow_grass(5).unwrap();
        assert_eq!(cell(&world, 2, 2), 20);
        assert_eq!(cell(&world, 3, 3), 0);

        let mut world = lot(4, array(4, &[], 0), array(4, &[], 20));
        world.arrays.remove(&TARGET_GRASS);
        let before = world.arrays.clone();
        assert!(world.grow_grass(5).is_err());
        assert_eq!(world.arrays, before);
    }
}
