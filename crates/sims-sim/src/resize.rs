//! The architecture's resize (0x4778fc): what setting the lot's size does
//! to the lot's arrays.
//!
//! The original calls it from the architecture's constructor (0x477867)
//! and from the house load's resize (0x415e36, in 0x415e20). Given a size
//! n, with the lot's size at architecture `+0x10`:
//!
//! 1. When n is the size, it returns 1 at once (`0x477912..0x477918`).
//! 2. It stores n (`0x477926`).
//! 3. When the first array (`+0x14`, Arry 0) is missing, or n is past its
//!    width (`[+0x14]+8`, 64), it makes every array again, 64 wide
//!    (`0x477c08..0x477f68`). That is how the constructor makes them; on a
//!    lot that has them it needs n above 64, which no house asks for. Not
//!    ported: [`ResizeError::Wider`].
//! 4. When n is not below the old size it goes to step 6 (`0x47793a`).
//! 5. The shrink (`0x477940..0x477c03`), with e = n − 1, clears the two
//!    edges of the smaller lot: edge 0 is the cells (e, r) for r from 0
//!    to e, then edge 1 the cells (c, e) for c from 0 to e (each array's
//!    cell is its column's (`[A+0xc][c]`, 0x47c278) row r). Cell (e, e)
//!    is cleared twice, the same way. For each cell:
//!    - the byte of `+0x60` and of `+0x64` (Arry 9 and 10) becomes 0xff
//!      (`0x47797c`, `0x47799f`; `0x477ad4`, `0x477afb`);
//!    - then for each level L, 0 and 1 (`esi` = `+0x2c` + 4L):
//!      - the floor's word (`+0x24` + 4L, Arry 1 and 101) becomes 0
//!        (`0x4779cb`, `0x477b2b`);
//!      - the word of `+0x2c` + 4L becomes 0 (`0x4779e2`, `0x477b43`);
//!      - the wall's 14-byte cell (`+0x44` + 4L, Arry 2 and 102) is
//!        cleared (memset 0x6362c0);
//!      - the word of `+0x3c` + 4L (Arry 3 and 103) becomes 0
//!        (`0x477a22`, `0x477b88`);
//!      - the byte of `+0x4c` + 4L becomes 0 (`0x477a4b`, `0x477bb6`);
//!      - the four light bytes at `[+0x68 + 4L] + 4 (64c + r)` become
//!        0x7f (`0x477a52..0x477a61`, `0x477bbd..0x477bcc`);
//!      - the byte at row 2r of the column of `+0x58` + 4L, an array 128
//!        tall, becomes 0 (`0x477a7e`, `0x477bed`).
//! 6. For any change of size (`0x477f6d..0x477f7d`): it generates the lawn
//!    with seed 0 ([`World::generate_grass`], 0x477f70 → 0x47b55c), over
//!    the arrays it kept or made; it rebuilds the coordinate tables
//!    (0x407704, writes `0x40775e`, `0x407764`), and stores n again.
//! 7. When the house's scene is there (`[0x6e5528]`, `0x477f80..0x477f88`),
//!    it turns the four corner tiles (0, 0), (e, 0), (e, e) and (0, e) by
//!    the view's rotation (0x434f58 with scene `+0x84`) and stores the
//!    least and greatest of their two coordinates as the view's bounds
//!    (`+0x70..+0x7c`, `0x478029..0x478114`), and returns 1.
//!
//! The port holds the arrays it reads as [`World::arrays`], by the Arry
//! chunk ID the loader reads into each (0x478599: `+0x14` Arry 0, `+0x18`
//! Arry 4, `+0x1c` and `+0x20` Arry 6 and 7, `+0x24` + 4L Arry 1 and 101,
//! `+0x34` + 4L Arry 8 and 108, `+0x3c` + 4L Arry 3 and 103, `+0x44` + 4L
//! Arry 2 and 102, `[+0x60]+4` Arry 9, and `[+0x64]+4` Arry 10). The
//! arrays at `+0x2c`, `+0x4c` and `+0x58` and the light vectors at
//! `+0x68` are no house's array and are not modeled, so their clears are
//! not either. The coordinate tables do not depend on the size (0x407704
//! fills the 64-tile turn table from 63 down), so the rebuild writes what
//! they held; the port turns tiles by arithmetic and has no table. The
//! view's bounds are worked out from the size and rotation where they are
//! read (`sims_vm`'s pick), so storing the size is all step 7 needs here;
//! turning a corner changes nothing else.

use crate::grass::{GRASS, TARGET_GRASS};
use crate::{FULL_SIZE, World};

/// The arrays' side, in tiles.
const FULL: usize = FULL_SIZE as usize;

/// The byte arrays whose edge cells a shrink sets to 0xff (`+0x60` and
/// `+0x64`).
pub const EDGE_FLAGS: [u16; 2] = [9, 10];

/// For each level, ground then upper: the floor array (`+0x24` + 4L,
/// 2-byte cells), the wall array (`+0x44` + 4L, 14-byte cells) and the
/// array at `+0x3c` + 4L (2-byte cells), whose edge cells a shrink clears.
pub const EDGE_CLEARED: [[(u16, usize); 3]; 2] =
    [[(1, 2), (2, 14), (3, 2)], [(101, 2), (102, 14), (103, 2)]];

/// Why a resize was refused. The lot is then unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResizeError {
    /// A size below 1: the original stores it and shrinks nothing.
    Size(i16),
    /// A size past the arrays' 64 tiles, for which the original makes
    /// every array again (`0x477c08`), which is not ported.
    Wider(i16),
    /// A lot that has arrays but lacks one the resize writes (Arry 9 and
    /// 10 may be missing), or has one not 64 by 64 with the cell size the
    /// loader gives it.
    Array(u16),
    /// The lawn's generator refused the grass arrays.
    Grass(String),
}

impl std::fmt::Display for ResizeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Size(size) => write!(f, "a lot resized to {size} tiles (0x4778fc)"),
            Self::Wider(size) => write!(
                f,
                "a lot resized to {size} tiles, past its arrays' 64: the architecture then makes \
                 every array again (0x477c08), which is not ported"
            ),
            Self::Array(id) => write!(
                f,
                "the lot's resize (0x4778fc) writes Arry {id}, which the lot lacks or holds at \
                 a shape other than 64 by 64 with the loader's cell size"
            ),
            Self::Grass(error) => write!(f, "the lot's resize regrows the lawn: {error}"),
        }
    }
}

impl std::error::Error for ResizeError {}

impl World {
    /// Sets the lot's size to `size` tiles the way the architecture's
    /// resize does (0x4778fc; see the module's documentation): nothing
    /// when the lot has that size, otherwise a shrink clears the smaller
    /// lot's two far edges on both levels, and any change generates the
    /// lawn again from seed 0 ([`World::generate_grass`]). Returns whether
    /// the size changed.
    ///
    /// A lot with no arrays at all stands for the lot the original holds
    /// before a house's arrays are read, whose arrays are not modeled
    /// ([`World::read_arrays`]): only its size is set. A lot with arrays
    /// must hold the grass and target grass and, to shrink,
    /// [`EDGE_CLEARED`], 64 by 64 with the loader's cell size. Each of
    /// [`EDGE_FLAGS`] may be missing, as a house load leaves it when the
    /// house does not hold it (the original ignores whether reading it
    /// worked); the shrink then has nothing of it to write. On an error
    /// the lot is unchanged.
    pub fn resize_architecture(&mut self, size: i16) -> Result<bool, ResizeError> {
        if size == self.size {
            return Ok(false);
        }
        if size < 1 {
            return Err(ResizeError::Size(size));
        }
        let side = usize::try_from(size).expect("positive");
        if side > FULL {
            return Err(ResizeError::Wider(size));
        }
        if self.arrays.is_empty() {
            self.size = size;
            return Ok(true);
        }
        let shrinks = size < self.size;
        let fits = |id: u16, stride: usize| {
            self.arrays.get(&id).map(|array| {
                array.width == FULL
                    && array.height == FULL
                    && array.stride == stride
                    && array.data.len() == FULL * FULL * stride
            })
        };
        // A grow writes only the grass. A shrink also writes the edges.
        // Arry 9 and 10 may be missing, as a house load leaves them when
        // the house does not hold them (the original ignores whether
        // reading them worked); a missing one is left missing.
        let required = [(GRASS, 1), (TARGET_GRASS, 1)]
            .into_iter()
            .chain(EDGE_CLEARED.iter().flatten().copied().filter(|_| shrinks));
        for (id, stride) in required {
            if fits(id, stride) != Some(true) {
                return Err(ResizeError::Array(id));
            }
        }
        for id in EDGE_FLAGS.into_iter().filter(|_| shrinks) {
            if fits(id, 1) == Some(false) {
                return Err(ResizeError::Array(id));
            }
        }
        // The original shrinks, then generates the lawn. The generator
        // reads and writes only the grass arrays, which the shrink does
        // not touch, so generating first gives the same lot, and a refusal
        // (which leaves the lot unchanged) comes before any write.
        self.generate_grass(0).map_err(ResizeError::Grass)?;
        if shrinks {
            self.clear_edges(side);
        }
        self.size = size;
        Ok(true)
    }

    /// The shrink's pass (`0x477940..0x477c03`) for a lot of `side`
    /// tiles: edge 0, the cells (side − 1, r), then edge 1, the cells
    /// (c, side − 1).
    fn clear_edges(&mut self, side: usize) {
        let edge = side - 1;
        let cells = (0..side)
            .map(|row| (edge, row))
            .chain((0..side).map(|column| (column, edge)));
        for (column, row) in cells {
            let cell = column * FULL + row;
            for id in EDGE_FLAGS {
                if let Some(array) = self.arrays.get_mut(&id) {
                    array.data[cell] = 0xff;
                }
            }
            for level in EDGE_CLEARED {
                for (id, stride) in level {
                    let array = self.arrays.get_mut(&id).expect("checked by the caller");
                    array.data[cell * stride..(cell + 1) * stride].fill(0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sims_formats::lot::Array;

    /// Every array the loader gives the lot, 64 by 64, each byte of array
    /// `id` set to `id` + 1 (wrapping), so a cleared cell shows, then
    /// sized `size`.
    fn lot(size: i16) -> World {
        let mut world = World::empty();
        for (id, stride) in [
            (0u16, 4usize),
            (1, 2),
            (2, 14),
            (3, 2),
            (4, 1),
            (6, 1),
            (7, 1),
            (8, 1),
            (9, 1),
            (10, 1),
            (101, 2),
            (102, 14),
            (103, 2),
            (108, 1),
        ] {
            world.arrays.insert(
                id,
                Array {
                    width: FULL,
                    height: FULL,
                    stride,
                    encoding: 0,
                    data: vec![(id as u8).wrapping_add(1); FULL * FULL * stride],
                },
            );
        }
        world.size = size;
        world
    }

    /// Cell (`x`, `y`) of array `id`.
    fn cell(world: &World, id: u16, [x, y]: [usize; 2]) -> &[u8] {
        let array = &world.arrays[&id];
        let at = (x * FULL + y) * array.stride;
        &array.data[at..at + array.stride]
    }

    /// Whether every byte of cell (`x`, `y`) of array `id` is as [`lot`]
    /// made it.
    fn kept(world: &World, id: u16, at: [usize; 2]) -> bool {
        cell(world, id, at)
            .iter()
            .all(|&b| b == (id as u8).wrapping_add(1))
    }

    /// The lawn [`World::generate_grass`] makes from seed 0.
    fn lawn() -> Vec<u8> {
        let mut world = lot(64);
        world.generate_grass(0).unwrap();
        world.arrays[&GRASS].data.clone()
    }

    #[test]
    fn the_same_size_changes_nothing() {
        let mut world = lot(52);
        let before = world.clone();
        assert_eq!(world.resize_architecture(52), Ok(false));
        assert_eq!(world.encode(), before.encode());
        // Nothing is checked first: 0x477912 returns before anything.
        let mut bare = World::empty();
        bare.size = 3;
        assert_eq!(bare.resize_architecture(3), Ok(false));
    }

    #[test]
    fn a_shrink_clears_both_far_edges_on_both_levels() {
        let mut world = lot(64);
        assert_eq!(world.resize_architecture(52), Ok(true));
        assert_eq!(world.size, 52);
        let edge = 51;
        // Edge 0, (e, r), then edge 1, (c, e), for r and c from 0 to e:
        // the corner (e, e) is on both.
        for i in 0..=edge {
            for at in [[edge, i], [i, edge]] {
                for id in EDGE_FLAGS {
                    assert_eq!(cell(&world, id, at), [0xff], "Arry {id} {at:?}");
                }
                for (id, stride) in EDGE_CLEARED.iter().flatten().copied() {
                    assert_eq!(cell(&world, id, at), vec![0; stride], "Arry {id} {at:?}");
                }
                // The arrays the shrink does not write.
                for id in [0, 4, 8, 108] {
                    assert!(kept(&world, id, at), "Arry {id} {at:?}");
                }
            }
        }
        // Inside the smaller lot, and past its edges (rows and columns 52
        // to 63, which the pass does not reach), every cell is kept.
        for at in [
            [0, 0],
            [50, 50],
            [edge, 52],
            [52, edge],
            [52, 10],
            [63, 63],
            [10, 63],
        ] {
            for id in [0, 1, 2, 3, 4, 8, 9, 10, 101, 102, 103, 108] {
                assert!(kept(&world, id, at), "Arry {id} {at:?}");
            }
        }
        // The lawn is generated again from seed 0, and is full grown.
        assert_eq!(world.arrays[&GRASS].data, lawn());
        assert_eq!(world.arrays[&TARGET_GRASS].data, lawn());
    }

    #[test]
    fn the_smallest_shrink_clears_a_four_tile_edge() {
        let mut world = lot(64);
        assert_eq!(world.resize_architecture(4), Ok(true));
        for i in 0..4 {
            assert_eq!(cell(&world, 102, [3, i]), [0; 14]);
            assert_eq!(cell(&world, 102, [i, 3]), [0; 14]);
        }
        assert!(kept(&world, 102, [2, 2]));
        assert!(kept(&world, 102, [4, 3]));
        assert!(kept(&world, 102, [3, 4]));
    }

    #[test]
    fn a_grow_keeps_every_array_but_the_lawn() {
        let mut world = lot(40);
        let before = world.clone();
        assert_eq!(world.resize_architecture(52), Ok(true));
        assert_eq!(world.size, 52);
        for (id, array) in before.arrays.iter() {
            if ![GRASS, TARGET_GRASS].contains(id) {
                assert_eq!(&world.arrays[id], array, "Arry {id}");
            }
        }
        assert_eq!(world.arrays[&GRASS].data, lawn());
        assert_eq!(world.arrays[&TARGET_GRASS].data, lawn());
        // Growing to the full 64 tiles keeps them too: 64 is not past the
        // arrays' width.
        let mut full = lot(52);
        assert_eq!(full.resize_architecture(64), Ok(true));
        assert_eq!(full.arrays[&102], before.arrays[&102]);
    }

    #[test]
    fn the_lawn_comes_from_seed_0_whatever_it_was_and_no_stream_moves() {
        let mut world = lot(64);
        world.arrays.get_mut(&GRASS).unwrap().data.fill(0x55);
        world.arrays.get_mut(&TARGET_GRASS).unwrap().data.fill(0x22);
        let (lot_rng, global_rng, crt_rng) = (world.lot_rng, world.global_rng, world.crt_rng);
        world.resize_architecture(30).unwrap();
        assert_eq!(world.arrays[&GRASS].data, lawn());
        assert_eq!(world.arrays[&TARGET_GRASS].data, lawn());
        assert_eq!(
            (world.lot_rng, world.global_rng, world.crt_rng),
            (lot_rng, global_rng, crt_rng)
        );
    }

    #[test]
    fn a_lot_without_arrays_only_takes_the_size() {
        for (from, to) in [(64, 52), (52, 64), (10, 4)] {
            let mut world = World::empty();
            world.size = from;
            let mut expected = world.clone();
            expected.size = to;
            assert_eq!(world.resize_architecture(to), Ok(true));
            assert_eq!(world.encode(), expected.encode());
        }
    }

    #[test]
    fn a_refused_resize_leaves_the_lot_unchanged() {
        let refused = |world: &mut World, size: i16| {
            let before = world.encode();
            let error = world.resize_architecture(size).unwrap_err();
            assert_eq!(world.encode(), before, "{error}");
            error
        };
        let mut world = lot(64);
        assert_eq!(refused(&mut world, 0), ResizeError::Size(0));
        assert_eq!(refused(&mut world, -4), ResizeError::Size(-4));
        assert_eq!(refused(&mut world, 65), ResizeError::Wider(65));
        assert!(refused(&mut world, 65).to_string().contains("0x477c08"));
        let mut bare = World::empty();
        assert_eq!(refused(&mut bare, 65), ResizeError::Wider(65));
        for id in [9, 10, 1, 2, 3, 101, 102, 103, GRASS, TARGET_GRASS] {
            if ![9, 10].contains(&id) {
                let mut missing = lot(64);
                missing.arrays.remove(&id);
                assert_eq!(refused(&mut missing, 52), ResizeError::Array(id));
            }
            let mut narrow = lot(64);
            let array = narrow.arrays.get_mut(&id).unwrap();
            array.stride += 1;
            array.data = vec![0; FULL * FULL * array.stride];
            assert_eq!(refused(&mut narrow, 52), ResizeError::Array(id));
        }
    }

    #[test]
    fn a_lot_without_arry_9_and_10_still_resizes() {
        // A house load leaves Arry 9 and 10 out when the house does not
        // hold them; the shrink leaves them out and clears the rest.
        let mut world = lot(64);
        world.arrays.remove(&9);
        world.arrays.remove(&10);
        assert_eq!(world.resize_architecture(52), Ok(true));
        assert!(!world.arrays.contains_key(&9) && !world.arrays.contains_key(&10));
        assert_eq!(cell(&world, 102, [51, 3]), [0; 14]);
        assert_eq!(world.resize_architecture(64), Ok(true));
        assert_eq!(world.size, 64);
    }

    #[test]
    fn a_grow_needs_only_the_grass_arrays() {
        // A grow writes no edge, so an edge array it would not touch is
        // not asked for.
        for id in [1, 2, 3, 101, 102, 103] {
            let mut world = lot(40);
            world.arrays.remove(&id);
            assert_eq!(world.resize_architecture(52), Ok(true), "Arry {id}");
            assert_eq!(world.arrays[&GRASS].data, lawn());
        }
    }
}
