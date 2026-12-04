//! Which subcategory buttons Buy Mode enables: the seven 8×8 availability
//! matrices `cWinCatalog`'s constructor builds (`0x5050e4`, writes
//! `0x50590a..0x505d6a`) and the button layout reads (`0x506765`).

use super::*;

/// The seven availability matrices, one per catalog (`BuyZone::catalog`:
/// 0 by room, 1 by function, 2 to 6 the commercial zones), each 8 rows by
/// 8 columns, as one flat block in the native layout.
///
/// 1.91 keeps them at `0x6f2c68..0x6f2e27` in reverse catalog order:
/// catalog `k`'s cell `(row, column)` is byte `(6 − k)·64 + 8·row + column`.
/// The constructor marks a cell for each catalog definition by first
/// matching bit, and a first-bit helper returns −1 when no supported bit
/// is set. Its byte write then lands in the cell before (the previous
/// row's last column, or the previous matrix's last row), so the block is
/// kept flat and those writes keep their native effect. The one write
/// that can fall outside the block (catalog 6, row 0, column −1, byte
/// `0x6f2c67`) touches no matrix and is dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuyAvailability {
    cells: [bool; MATRIX_BYTES],
}

/// Seven 8×8 byte matrices (`0x6f2c68..0x6f2e27`).
const MATRIX_BYTES: usize = 7 * 64;

impl Default for BuyAvailability {
    fn default() -> Self {
        Self {
            cells: [false; MATRIX_BYTES],
        }
    }
}

impl BuyAvailability {
    /// Builds the matrices from every catalog definition, as `0x5050e4`
    /// does over the catalog list (`0x4ce31a`, loop `0x50590a..0x505d73`).
    pub fn build<'a>(items: impl IntoIterator<Item = &'a BuyItem>) -> Self {
        let mut out = Self::default();
        for item in items {
            out.add(&SortWords::of(item));
        }
        out
    }

    /// Marks one definition's cells (one iteration of
    /// `0x50590a..0x505d6a`).
    pub(super) fn add(&mut self, words: &SortWords) {
        // By room (`0x4cb905`: room word nonzero): row = first room bit
        // (`0x5070c3`), column = first function bit (`0x507152`); the
        // write is `0x50592d` into `0x6f2de8`.
        if words.room != 0 {
            self.mark(
                0,
                first_bit(words.room, &ROOM_BITS),
                first_bit(words.function, &FUNCTION_BITS),
            );
        }
        // The commercial zones (`0x4cba72`, `0x4cba8d`, `0x4cbaa8`,
        // `0x4cbac3`, `0x4cbade`: the zone's word nonzero): for each of the
        // zone's category bits that is set (`0x4cb9cd` and its twins), row
        // = the bit's position (0 to 3, or 7 for `0x80`), column = first
        // function bit. Writes `0x5059f3`… (`0x6f2d68`), `0x505ac1`…
        // (`0x6f2d28`), `0x505b8f`… (`0x6f2ce8`), `0x505c5d`… (`0x6f2ca8`)
        // and `0x505d2b`… (`0x6f2c68`).
        for (zone, &word) in COMMERCIAL_ZONES.iter().zip(&words.zones) {
            if word == 0 {
                continue;
            }
            for bit in COMMERCIAL_BITS {
                if word & bit != 0 {
                    self.mark(
                        zone.catalog(BuySort::ByFunction),
                        bit.trailing_zeros() as i32,
                        first_bit(words.function, &FUNCTION_BITS),
                    );
                }
            }
        }
        // By function (`0x4cb99a` function word and `0x4cb9b2` subsort word
        // nonzero): row = first function bit (`0x507152`), column = the
        // subsort's column (`0x5071e5`); the write is `0x505d61` into
        // `0x6f2da8`.
        if words.function != 0 && words.subsort != 0 {
            self.mark(
                1,
                first_bit(words.function, &FUNCTION_BITS),
                subsort_column(words.subsort),
            );
        }
    }

    /// Sets catalog `catalog`'s cell `(row, column)`, with the native flat
    /// addressing (`(6 − catalog)·64 + 8·row + column`).
    fn mark(&mut self, catalog: usize, row: i32, column: i32) {
        let offset = (6 - catalog as i32) * 64 + row * 8 + column;
        if let Ok(offset) = usize::try_from(offset)
            && let Some(cell) = self.cells.get_mut(offset)
        {
            *cell = true;
        }
    }

    /// Whether catalog `catalog`'s matrix marks `(row, column)`.
    pub fn marked(&self, catalog: usize, row: usize, column: usize) -> bool {
        if catalog > 6 || row > 7 || column > 7 {
            return false;
        }
        self.cells[(6 - catalog) * 64 + row * 8 + column]
    }

    /// Whether `0x506765` enables subcategory button `sub` inside category
    /// `category` of catalog `catalog` (`category` is the matrix row: the
    /// residential category, or the commercial button's column 0 to 3 or 7).
    ///
    /// - By room (`0x506fe7`) and every commercial zone (`0x506a19`,
    ///   `0x506ad1`, `0x506b89`, `0x506c41`, `0x506cfc`): the cell.
    /// - By function: buttons 0 to 3 and 6 read the cell (`0x506f1f`,
    ///   `0x506dd3`). Buttons 4 and 5 read it only in row 7, the one row
    ///   that shows them (`0x506e97`, `0x506e1a`); elsewhere they are hidden
    ///   and stay enabled. Button 7 never reads a matrix (`0x506d79..
    ///   0x506da2`) and is always enabled.
    pub fn subcategory_enabled(&self, catalog: usize, category: usize, sub: usize) -> bool {
        match (catalog, sub) {
            (1, 7) => true,
            (1, 4 | 5) if category != 7 => true,
            _ => self.marked(catalog, category, sub),
        }
    }
}

/// The commercial zones, in the order of [`SortWords::zones`].
const COMMERCIAL_ZONES: [BuyZone; 5] = [
    BuyZone::Downtown,
    BuyZone::Vacation,
    BuyZone::Community,
    BuyZone::StudioTown,
    BuyZone::MagicTown,
];

/// The sort words of one definition that `0x5050e4` reads: room (`+0x4e`),
/// function (`+0x50`), function subsort (`+0xbc`) and the five commercial
/// zones' words, in [`COMMERCIAL_ZONES`] order.
pub(super) struct SortWords {
    pub(super) room: u16,
    pub(super) function: u16,
    pub(super) subsort: u16,
    pub(super) zones: [u16; 5],
}

impl SortWords {
    /// `item`'s sort words.
    fn of(item: &BuyItem) -> Self {
        Self {
            room: item.room_sort,
            function: item.function_sort,
            subsort: item.function_subsort,
            zones: COMMERCIAL_ZONES.map(|zone| item.sort_word(zone)),
        }
    }
}

/// The position of the first bit of `order` set in `word`, or −1 (the
/// first-bit helpers `0x5070c3` and `0x507152`, through `0x4cb8e7` and
/// `0x4cb91d`).
fn first_bit(word: u16, order: &[u16; 8]) -> i32 {
    order
        .iter()
        .position(|&bit| word & bit != 0)
        .map_or(-1, |i| i as i32)
}

/// The function subsort's column (`0x5071e5`, through `0x4cb979`): the
/// first of `0x01`, `0x02`, `0x04`, `0x08`, `0x20`, `0x40` gives 0 to 5;
/// then `0x10` or `0x80` gives 6; otherwise −1.
fn subsort_column(subsort: u16) -> i32 {
    match first_bit(subsort, &[0x01, 0x02, 0x04, 0x08, 0x20, 0x40, 0x10, 0x80]) {
        7 => 6,
        column => column,
    }
}
