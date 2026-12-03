//! The original's grass: a shaded color per tile corner, filled in
//! four-pixel columns from a dithered palette.
//!
//! Read from the original's code (addresses are in the game's recovered
//! image; see `docs/decisions/`):
//!
//! - **Palette** (0x49c8d3, 0x49e6cf). 32 grass colors run from brown to
//!   green by the tile's grass value. Each has 128 shades running from a
//!   light color to a dark one. A shade is a 4 by 2 block of pixels: the
//!   shade's own color, with two pixels taken 8 and 6 shades lighter
//!   (the "dither offsets" 0, 8, 0, 6), and the second row mirrored.
//! - **Shading** (0x4a4994, 0x4a4783, 0x4c47f7). A sun lights the terrain.
//!   Each vertex takes the mean of the squared light on the six triangles
//!   around it, becomes a shade from 0 (lit) to 127, and is jittered by up
//!   to two shades from the original's random generator, seeded the same
//!   each time. A tile with a wall on its far edge in the view is 64 shades
//!   darker along that edge. The sun stays where it is when the camera
//!   turns: it always stands toward the view's +x. It stands π/10 from
//!   the zenith by day, 2π/10 at dusk and dawn and 3π/10 at night
//!   (`latitude`), so the grass darkens after dark. Nothing else lights
//!   it: the grass is drawn straight from the palette (0x49da21,
//!   0x49d8fb), whatever room 0's light.
//! - **Presets** (0x4c4648). A few lots, by house number, take other
//!   ground colors and a lower sun ([`Ground`]).
//! - **Grass color** (0x49cd43). Each corner averages the four tiles' grass
//!   values around it and scales them to 0 to 31.
//! - **Columns** (0x49dacd, 0x49da21). A tile is drawn in columns four
//!   pixels wide. The shade and the grass color are interpolated down each
//!   column between the tile's edges, in 256ths.
//!
//! - **Blades** (0x49dfbd, 0x49d79d, 0x49d8fb, 0x49cf9f). 4800 blades are
//!   scattered over a tile's shape once per zoom, each with a rank, from a
//!   fixed seed. A tile draws the blades whose rank falls in a window: as
//!   many as its grass value asks for (500 to 1200, a quarter at the far
//!   zoom), starting at an offset from a random map the lot's size on a
//!   side. A blade is one to four pixels tall and up to 30 shades either
//!   side of 30 shades darker than the ground under it.
//!   A floor grows none, but a floor split by a diagonal wall keeps the
//!   count of the tile drawn before it (0x49d14b), the tiles taken in
//!   the original's drawing order.
//! - **Gates** (0x49cf02..0x49cf6d). Before a tile's corners take their
//!   grass colors, two flags can override them. The build tools' terrain
//!   flags ([`TerrainFlags`]) draw a marked tile in one of two highlight
//!   colors without blades. The blue preset gives the ring of tiles
//!   nearest the lot's edge color 0, its blue ([`Ground::Blue`]). The
//!   third gate there, a sprite-grass pick (+0x81 at 0x49cfd9), never
//!   runs: only the constructor writes its flag, and nothing reads what
//!   it picks (see `docs/decisions/20261203-sims-render-terrain-prep-gates.md`).
//!
//! The vertex jitter and the blade map both depend on the lot's size (52
//! for the Goth house, not the arrays' 64): each draws from its stream
//! once per vertex or tile of the lot.

use crate::camera::{ARRAY_SIZE, Camera};
use crate::lot::{self, Lot};
use std::sync::OnceLock;

/// Grass colors: brown to green.
pub const COLORS: usize = 32;
/// Shades of each color: lit to dark.
pub const SHADES: usize = 128;
const MAX_SHADE: i32 = SHADES as i32 - 1;

const LIGHT_GREEN: u32 = 0x50743b;
const DARK_GREEN: u32 = 0x0e3508;
const LIGHT_BROWN: u32 = 0x9d7541;
const DARK_BROWN: u32 = 0x513c12;

/// The ground's colors and sun on a lot, which the original picks by the
/// house number (global 10) and whether it is day (global 4 is 0), each
/// time the terrain is set up (0x4c4648).
///
/// Each preset's setter (0x49e1ba and on) stores the light and dark ends
/// of the greenest grass and of the brownest, and two flags the sun's
/// angle reads ([`Ground::latitude`]), then rebuilds the palette. The
/// lots checked, in order: 28 to 29 and 46 to 48 take sand, 40 to 42
/// snow, 95 to 96 autumn, 90 to 94 a dim green and 99 a blue; any other
/// takes the ordinary grass. Only sand and snow differ after dark.
///
/// Each setter also stores the ends of two highlight palettes (+0xbc to
/// +0xc8, built at 0x49cc06 and 0x49cc22), which a tile the build tools
/// flag is drawn from ([`TerrainFlags`]), and the blue sets a flag
/// (+0x8d) that gives its lot's rim tiles color 0 (0x49cf26). Not
/// ported: the 12 bytes each setter copies to 0x6c6290 (nothing was found
/// reading them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Ground {
    /// The ordinary grass (0x49e1ba).
    #[default]
    Grass,
    /// Sand by day and after dark (0x49e229).
    Sand,
    SandAfterDark,
    /// Snow by day and after dark (0x49e2aa).
    Snow,
    SnowAfterDark,
    /// Autumn leaves (0x49e3f3).
    Autumn,
    /// A dim green under a lower sun (0x49e388).
    Dim,
    /// Snow-white grass over blue (0x49e323), under a fixed sun.
    Blue,
}

/// How many [`Ground`]s there are.
const GROUNDS: usize = 8;

impl Ground {
    /// The preset a lot takes: its house number (global 10) and time of
    /// day (global 4: 0 day, 1 dusk, 2 night, 3 dawn) as 0x4c4648 reads
    /// them.
    pub fn of(house: i16, time_of_day: i16) -> Self {
        let day = time_of_day == 0;
        match house {
            28..=29 | 46..=48 if day => Self::Sand,
            28..=29 | 46..=48 => Self::SandAfterDark,
            40..=42 if day => Self::Snow,
            40..=42 => Self::SnowAfterDark,
            95..=96 => Self::Autumn,
            90..=94 => Self::Dim,
            99 => Self::Blue,
            _ => Self::Grass,
        }
    }

    /// The light and dark ends of the greenest grass color, then of the
    /// brownest (the setters' +0x50, +0x54, +0x58 and +0x5c).
    fn ends(self) -> [u32; 4] {
        match self {
            Self::Grass => [LIGHT_GREEN, DARK_GREEN, LIGHT_BROWN, DARK_BROWN],
            Self::Sand => [LIGHT_GREEN, DARK_GREEN, 0xdcd2aa, 0xbdb38b],
            Self::SandAfterDark => [LIGHT_GREEN, DARK_GREEN, 0x786e46, 0x594f27],
            Self::Snow => [0xe6f0ff, 0xa1b4d2, LIGHT_BROWN, DARK_BROWN],
            Self::SnowAfterDark => [0x828c9b, 0x6e6e82, LIGHT_BROWN, DARK_BROWN],
            Self::Autumn => [0x907a38, 0x683c20, 0x754b28, 0x3a260e],
            Self::Dim => [0x505c48, 0x0e180a, 0x5a482b, 0x47460f],
            Self::Blue => [0xe6f0ff, 0xa1b4d2, 0x14148c, 0x14148c],
        }
    }

    /// The light and dark ends of the two highlight palettes (+0xbc and
    /// +0xc0, then +0xc4 and +0xc8): a green and a red on most grounds.
    fn highlights(self) -> [u32; 4] {
        const GREEN: [u32; 2] = [0x14d525, 0x001400];
        const RED: [u32; 2] = [0xfe242e, 0x140000];
        let [first, second] = match self {
            Self::Grass | Self::Sand | Self::SandAfterDark => [GREEN, RED],
            Self::Snow | Self::SnowAfterDark => [[0, 0], RED],
            Self::Autumn => [[0xb47832, 0x502819], RED],
            Self::Dim => [[0x5a645a, 0x181a18], [0x2e3030, 0x141614]],
            Self::Blue => [[0xffffff, 0xffffff], RED],
        };
        [first[0], first[1], second[0], second[1]]
    }

    /// Whether the lot's rim tiles take grass color 0 (+0x8d, which only
    /// the blue's setter sets, 0x49e379; the others and the constructor
    /// clear it).
    fn rimmed(self) -> bool {
        self == Self::Blue
    }

    fn index(self) -> usize {
        self as usize
    }

    /// The sun's angle from the zenith (0x49e45e). With neither of the
    /// preset's flags set it is `latitude`. The dim green's flag (+0x8c)
    /// lowers it to 1, 1.5, 2 and 1.5 tenths of π for times 0 to 3 (0 for
    /// any other); the blue's (+0x8d) holds it at a tenth of π.
    pub fn latitude(self, time_of_day: i16) -> f32 {
        let tenths = match self {
            Self::Dim => match time_of_day {
                0 => 0.1,
                1 | 3 => 0.15,
                2 => 0.2,
                _ => return 0.0,
            },
            Self::Blue => 0.1,
            _ => return latitude(time_of_day),
        };
        (f64::from(std::f32::consts::PI) * tenths) as f32
    }
}
/// How many shades lighter each of a block's four columns is.
const DITHER: [i32; 4] = [0, 8, 0, 6];
/// The jitter's seed and reach (`fJitterRandSeed`, `fJitterEnvelope`).
const JITTER_SEED: u32 = 0x40de9;
const JITTER: u32 = 3;
/// Shades added along a wall.
const WALL_SHADE: i32 = 64;

const BLADE_SEED: u32 = 0x4aa4_7b44;
/// Grass values at and below which the fewest blades grow, and at and
/// above which the most do; brown grass's blades are a pixel shorter.
const SPARSE: i32 = -73;
const DENSE: i32 = 85;
/// The fewest and most blades a tile draws at High terrain detail
/// ([`TerrainDetail::High`]), and the blades scattered over a tile shape
/// (`max(most × 4, 500)`, 0x49dfbd).
const FEWEST: i32 = 500;
const MOST: i32 = 1200;
const BLADES: i32 = 4800;

/// The Options panel's Terrain Detail (`0x4e6025` → `0x4c4243` /
/// `0x4c425a` / `0x4c4271` → the grass renderer's `0x49c314`). It sets
/// only the grass blades: how many a tile draws and how many the scatter
/// holds. High is the grass renderer's own default (its constructor
/// `0x49c0e3` calls `0x49c314(2)`).
///
/// | level | blades on (`+0x80`) | fewest (`+0xd0`) | most (`+0xd4`) | scatter (`+0xdc`) |
/// | --- | --- | --- | --- | --- |
/// | High (2) | yes | 500 | 1200 | 4800 |
/// | Medium (1) | yes | 300 | 800 | 3200 |
/// | Low (0) | no | 0 | 0 | 500 |
///
/// A tile's start is its random offset modulo `scatter − count`
/// (0x49d1ff), so at Medium every blade drawn ranks below 3200: the
/// scatter the original builds for Medium is the first 3200 blades of
/// High's, drawn from the same seed in rank order, and the High scatter
/// serves both. At Low no tile draws a blade (0x49d0e0: `+0x80` clear).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum TerrainDetail {
    Low,
    Medium,
    #[default]
    High,
}

impl TerrainDetail {
    /// The fewest and most blades a tile draws and the blades scattered
    /// over a tile shape, or None when no blades are drawn.
    const fn blades(self) -> Option<(i32, i32, i32)> {
        match self {
            Self::High => Some((FEWEST, MOST, BLADES)),
            Self::Medium => Some((300, 800, 3200)),
            Self::Low => None,
        }
    }
}
/// Tallest blade at each zoom (index 1 far to 3 near), in pixels.
const BLADE_HEIGHT: [i32; 4] = [0, 1, 1, 4];
/// Blade shades relative to the ground: 30 more, plus or minus up to 30.
const BLADE_SHADE: i32 = 30;
const BLADE_SPREAD: u32 = 31;

/// A 4 by 2 block of 16-bit (5-6-5) pixels: the first row, then the
/// second.
pub type Block = [u16; 8];

/// A block per grass color and shade.
pub type Palette = [[Block; SHADES]; COLORS];

/// The ordinary grass's dithered palette, a block per grass color and
/// shade.
pub fn palette() -> &'static Palette {
    palette_of(Ground::Grass)
}

/// A preset's dithered palette (0x49c8d3, 0x49e6cf).
pub fn palette_of(ground: Ground) -> &'static Palette {
    built(ground, false)
}

/// The highlight palettes a flagged tile is drawn from (+0x74, built at
/// 0x49cc06 and 0x49cc22 with the preset's +0xbc to +0xc8), laid out as a
/// [`Palette`]: color 0 is the first, color 1 the second, and every
/// higher color repeats the second. A flagged tile's corners all take
/// one of colors 0 and 1, so no higher one is read.
pub fn highlight_palette_of(ground: Ground) -> &'static Palette {
    built(ground, true)
}

fn built(ground: Ground, highlight: bool) -> &'static Palette {
    static PALETTES: [OnceLock<Box<Palette>>; 2 * GROUNDS] =
        [const { OnceLock::new() }; 2 * GROUNDS];
    PALETTES[ground.index() + usize::from(highlight) * GROUNDS].get_or_init(|| {
        let mut p = Box::new([[[0; 8]; SHADES]; COLORS]);
        for (i, row) in p.iter_mut().enumerate() {
            let [light, dark] = if highlight {
                let ends = ground.highlights();
                if i == 0 {
                    [ends[0], ends[1]]
                } else {
                    [ends[2], ends[3]]
                }
            } else {
                let [light_green, dark_green, light_brown, dark_brown] = ground.ends();
                let t = i as f32 / (COLORS - 1) as f32;
                [
                    blend(light_brown, light_green, t),
                    blend(dark_brown, dark_green, t),
                ]
            };
            *row = shades_between(light, dark);
        }
        p
    })
}

/// One color's dithered shades from `light` to `dark` (0x49e6cf).
fn shades_between(light: u32, dark: u32) -> [Block; SHADES] {
    let shade = |j: i32| rgb565(blend(light, dark, j as f32 / SHADES as f32));
    std::array::from_fn(|j| {
        let j = j as i32;
        let mut block = [shade(j); 8];
        for (k, &offset) in DITHER.iter().enumerate() {
            if offset != 0 {
                block[k] = shade(j - offset);
                block[7 - k] = shade(j - offset);
            }
        }
        block
    })
}

/// Blends two 0xRRGGBB colors, truncating each channel and keeping it
/// within 0 to 255 (0x49cc39).
fn blend(a: u32, b: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let (a, b) = (((a >> shift) & 255) as i32, ((b >> shift) & 255) as i32);
        let v = (f64::from(b - a) * f64::from(t) + f64::from(a)).trunc();
        v.clamp(0.0, 255.0) as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// 0xRRGGBB to 5-6-5, dropping the low bits (0x49f0ae).
fn rgb565(c: u32) -> u16 {
    (((c >> 8) & 0xf800) | ((c >> 5) & 0x07e0) | ((c >> 3) & 0x1f)) as u16
}

/// A 5-6-5 pixel widened to 8 bits a channel.
pub fn widen(p: u16) -> [u8; 3] {
    let (r, g, b) = ((p >> 11) as u8, ((p >> 5) & 63) as u8, (p & 31) as u8);
    [
        (r << 3) | (r >> 2),
        (g << 2) | (g >> 4),
        (b << 3) | (b >> 2),
    ]
}

/// The original's random generator (0x46f457): a 32-bit linear
/// congruential step returning bits 16 to 47 of the product.
struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        let product = u64::from(self.0) * 0x41c6_4e6d + 0x3039;
        self.0 = product as u32;
        (product >> 16) as u32
    }

    /// A small signed jitter: the smaller of two draws below `reach`,
    /// negated half the time (0x46f49b).
    fn jitter(&mut self, reach: u32) -> i32 {
        let a = self.next() % reach;
        let b = self.next() % reach;
        let m = a.min(b) as i32;
        if self.next() & 1 != 0 { -m } else { m }
    }
}

/// The sun's angle from the zenith at a time of day (global 4: 0 day, 1
/// dusk, 2 night, 3 dawn), on a lot whose [`Ground`] sets neither flag.
///
/// Signal 0xdd goes out at the end of every load (0x416060) and on each
/// change of the time of day. The panels' handler passes global 4 to the
/// grass (0x4c41bf), whose override (0x49e45e) hands it to the setter
/// (0x4a4551) when neither of its two preset flags is set. The setter sets
/// 1, 2, 3 or 2 tenths of the float π for 0 to 3 (doubles 0x668348,
/// 0x667ac8, 0x668710), 0 for any other value, and shades the grass again.
///
/// The grass's constructor sets a float 9 ulps short of the setter's
/// tenth of π (0x3ea0d973 at 0x49c187, against 0x3ea0d97c), which a lot
/// drawn without a load would keep; that is not modelled.
fn latitude(time_of_day: i16) -> f32 {
    let tenths = match time_of_day {
        0 => 0.1,
        1 | 3 => 0.2,
        2 => 0.3,
        _ => return 0.0,
    };
    (f64::from(std::f32::consts::PI) * tenths) as f32
}

/// Light on a slope by day ([`light_table_at`] at [`latitude`] 0).
#[cfg(test)]
fn light_table() -> [[f32; 11]; 11] {
    light_table_at(latitude(0))
}

/// Light on a slope, for height differences -5 to 5 along each axis
/// (0x4c47f7): the squared cosine between the sun, `latitude` radians from
/// the zenith, and the slope's normal.
fn light_table_at(latitude: f32) -> [[f32; 11]; 11] {
    // libm stands in for the x87's sine and cosine; both are within an
    // ulp of a double, far finer than the f32 they are rounded to.
    let (sin, cos) = (
        libm::sin(f64::from(latitude)),
        libm::cos(f64::from(latitude)),
    );
    // Longitude 0: the sun stands toward +x of the view.
    let v = [sin as f32, -0.0f32, cos as f32];
    let length = v
        .iter()
        .map(|&c| f64::from(c) * f64::from(c))
        .sum::<f64>()
        .sqrt();
    let inverse = 1.0 / length;
    let sun = v.map(|c| (f64::from(c) * inverse) as f32);
    // A tile's width in height units: twice the square root of 6
    // (0x434df6), so a height step of a units is a slope of a / run.
    let run = (2.0 * 6.0f64.sqrt()) as f32;
    let mut table = [[0.0; 11]; 11];
    for (i, row) in table.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            let (a, b) = (i as i32 - 5, j as i32 - 5);
            let dot = (f64::from(a) * f64::from(sun[0])
                + f64::from(b) * f64::from(sun[1])
                + f64::from(run) * f64::from(sun[2])) as f32;
            let length = (f64::from(a * a + b * b) + f64::from(run) * f64::from(run)).sqrt();
            let c = f64::from(dot) / length;
            *cell = (c * c) as f32;
        }
    }
    table
}

fn lookup(table: &[[f32; 11]; 11], a: i32, b: i32) -> f32 {
    table[(a + 5).clamp(0, 10) as usize][(b + 5).clamp(0, 10) as usize]
}

/// The truncated product of a nonnegative f64 and 127, exactly as the x87
/// computes it in 64-bit precision.
fn times_127(x: f64) -> i32 {
    if !(x.is_finite() && x > 0.0) {
        return 0;
    }
    let bits = x.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    let mantissa = (bits & ((1 << 52) - 1)) | if exponent == 0 { 0 } else { 1 << 52 };
    let shift = exponent.max(1) - 1075;
    let product = u128::from(mantissa) * 127;
    let whole = if shift >= 0 {
        product.checked_shl(shift as u32).unwrap_or(u128::MAX)
    } else if shift > -128 {
        product >> (-shift)
    } else {
        0
    };
    whole.min(i32::MAX as u128) as i32
}

/// The grass of a lot as one camera rotation sees it: per view tile, the
/// shade and the grass color at its corners, in the original's corner
/// order (0, 1), (0, 0), (1, 0), (1, 1).
pub struct Grass {
    pub shades: Vec<[u8; 4]>,
    pub colors: Vec<[u8; 4]>,
    /// How many blades each view tile draws, and the rank they start at.
    pub blades: Vec<(i32, i32)>,
    /// Tiles brown enough that their blades are a pixel shorter.
    short: Vec<bool>,
    /// The blades of each column of a tile at this zoom, by rank.
    scatter: &'static [Vec<Blade>],
    /// The lot's ground colors.
    pub ground: Ground,
    /// Each view tile's highlight (+0x37c: 0 none, else 1 plus the
    /// highlight color), empty when no tile is flagged.
    forced: Vec<u8>,
}

/// The build tools' terrain flags (0x6e5810): a byte per view tile, 64 on
/// a side, which the tools allocate (0x490ce8) and mark (0x4910d5,
/// 0x49122e). The grass reads two bits of a tile's byte as it prepares
/// the tile (0x49ce42..0x49ce72, +0x37c): bit 0 draws the tile in the
/// first highlight color, else bit 1 in the second. Either way the tile
/// draws every corner in that color ([`highlight_palette_of`]), over its
/// own shades, and draws no blades (0x49d8fb). The other bits are the
/// tools' own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerrainFlags {
    bits: Vec<u8>,
}

impl Default for TerrainFlags {
    fn default() -> Self {
        Self {
            bits: vec![0; N * N],
        }
    }
}

impl TerrainFlags {
    /// No tile flagged.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the flags of a view tile; a tile off the map is ignored.
    pub fn set(&mut self, view: [i32; 2], bits: u8) {
        if let Some(i) = Grass::index(view) {
            self.bits[i] = bits;
        }
    }

    /// The flags of a view tile (0 off the map).
    pub fn get(&self, view: [i32; 2]) -> u8 {
        Grass::index(view).map_or(0, |i| self.bits[i])
    }

    /// The highlight a tile's flags pick (0x49ce5e): 1 for bit 0, else 2
    /// for bit 1, else 0.
    fn forced(&self, i: usize) -> u8 {
        let bits = self.bits[i];
        if bits & 1 != 0 {
            1
        } else if bits & 2 != 0 {
            2
        } else {
            0
        }
    }
}

/// Cached blade scatters for zooms 1 (far), 2 (medium), and 3 (near).
fn cached_scatter(zoom: u32) -> &'static [Vec<Blade>] {
    static SCATTERS: OnceLock<[Vec<Vec<Blade>>; 3]> = OnceLock::new();
    let all = SCATTERS.get_or_init(|| [scatter(1), scatter(2), scatter(3)]);
    &all[(zoom.clamp(1, 3) - 1) as usize]
}

/// One blade of the scatter: its rank, height, column offset (0 to 3),
/// depth down the column (0 to 1) and shade offset (0 to 60).
///
/// Compact 8-byte layout keeps each column's scatter table L1-resident.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Blade {
    down: f32,
    rank: u16,
    height: u8,
    /// Packed `(dx << 6) | shade` (`dx` in `0..=3`, `shade` in `0..=60`).
    dx_shade: u8,
}

impl Blade {
    #[inline]
    fn dx(self) -> i32 {
        i32::from(self.dx_shade >> 6)
    }

    #[inline]
    fn shade(self) -> i32 {
        i32::from(self.dx_shade & 0x3f)
    }
}

/// The blades scattered over one tile shape at a zoom (0x49dfbd), as many
/// as High terrain detail scatters.
fn scatter(zoom: u32) -> Vec<Vec<Blade>> {
    scatter_of(zoom, (MOST * 4).max(FEWEST))
}

/// The first `total` blades scattered over one tile shape at a zoom
/// (0x49dfbd builds `+0xdc` of them).
fn scatter_of(zoom: u32, total: i32) -> Vec<Vec<Blade>> {
    let zoom = zoom.clamp(1, 3);
    let columns = (8i32 << zoom) / 4;
    // Pixels in half a tile: columns of 8, 24, 40, ... pixels.
    let half = (columns - 1) * columns * 16 / 2 + columns * 8;
    let mut lists = vec![Vec::new(); (2 * columns) as usize];
    let mut random = Random(BLADE_SEED);
    let tallest = BLADE_HEIGHT[zoom as usize];
    for rank in 0..total {
        let r = random.next() % (2 * half) as u32;
        let left = (r as i32) < half;
        let mut rest = r as i32 % half;
        let mut column = 0;
        if rest > 0 {
            let mut size = 8;
            while rest >= size {
                rest -= size;
                column += 1;
                size += 16;
                if rest <= 0 {
                    break;
                }
            }
        }
        if !left {
            column = 2 * columns - column - 1;
        }
        let dx = (random.next() & 3) as u8;
        let down = (f64::from(random.next() % 4001) * 0.000_249_937_515_621_094_75) as f32;
        let mut shade = (random.next() % BLADE_SPREAD) as i32;
        if random.next() & 1 != 0 {
            shade = -shade;
        }
        let mut height = tallest;
        if height > 1 {
            height -= (random.next() % (height / 2) as u32) as i32;
        }
        if let Some(list) = lists.get_mut(column as usize) {
            let packed_shade = (BLADE_SHADE + shade) as u8;
            debug_assert!(dx < 4 && packed_shade < 64);
            list.push(Blade {
                down,
                rank: rank as u16,
                height: height as u8,
                dx_shade: (dx << 6) | packed_shade,
            });
        }
    }
    lists
}

/// The last blade ranked below `threshold`, searching from `start` (the
/// original's galloping search at 0x49d79d).
fn select(blades: &[Blade], threshold: i32, start: usize) -> usize {
    let count = blades.len();
    let mut step = count / 2;
    let mut at = start;
    while step != 0 {
        let i = step + at;
        if i < count && i32::from(blades[i].rank) < threshold {
            at = i;
        } else {
            step >>= 1;
        }
    }
    at
}

const N: usize = ARRAY_SIZE as usize;

impl Grass {
    /// The grass at High terrain detail ([`Grass::with_detail`]).
    pub fn new(lot: &Lot, camera: &Camera) -> Self {
        Self::with_detail(lot, camera, TerrainDetail::High)
    }

    /// The grass of `lot` as `camera` sees it, its blades as `detail` sets
    /// them ([`TerrainDetail`]).
    pub fn with_detail(lot: &Lot, camera: &Camera, detail: TerrainDetail) -> Self {
        Self::build(lot, camera, detail, None)
    }

    /// The grass as [`Grass::with_detail`] has it, with the tiles `flags`
    /// marks drawn in the highlight colors ([`TerrainFlags`]).
    pub fn with_flags(
        lot: &Lot,
        camera: &Camera,
        detail: TerrainDetail,
        flags: &TerrainFlags,
    ) -> Self {
        Self::build(lot, camera, detail, Some(flags))
    }

    fn build(
        lot: &Lot,
        camera: &Camera,
        detail: TerrainDetail,
        flags: Option<&TerrainFlags>,
    ) -> Self {
        let rotation = camera.rotation & 3;
        let inside = |v: i32| v.clamp(0, ARRAY_SIZE - 1);
        // A view tile's terrain heights, corners in view order
        // (0x479567).
        let heights = |x: i32, y: i32| -> [i32; 4] {
            let [lx, ly] = camera.unrotate_tile([inside(x), inside(y)]);
            let h = lot.heights[Lot::cell(lx as usize, ly as usize)];
            std::array::from_fn(|n| i32::from(h[(n + 4 - usize::from(rotation)) & 3]))
        };
        let ground = Ground::of(lot.house, lot.time_of_day);
        let table = light_table_at(ground.latitude(lot.time_of_day));
        let sw = |c: [i32; 4]| lookup(&table, c[0] - c[3], c[1] - c[0]);
        let ne = |c: [i32; 4]| lookup(&table, c[1] - c[2], c[3] - c[2]);
        // The vertices run 1 to the lot's size less one, x outer, each
        // taking its jitter from one stream (0x4a4a43). They count from
        // the lot's least corner in the view, as the blade map does below:
        // the view tile is (i + [lot+0x70], j + [lot+0x78]) (0x4a4791..
        // 0x4a47a0, loop 0x4a4a43..0x4a4aa2), the least x and y 0x4791a6
        // keeps (0x47925c..0x479337).
        let side = lot.size.clamp(1, N) as i32;
        let last = side - 1;
        let ends = [camera.rotate_tile([0, 0]), camera.rotate_tile([last, last])];
        let least = [ends[0][0].min(ends[1][0]), ends[0][1].min(ends[1][1])];
        let mut random = Random(JITTER_SEED);
        let mut vertex = vec![0u8; N * N];
        for x in least[0] + 1..least[0] + side {
            for y in least[1] + 1..least[1] + side {
                let p0 = heights(x, y);
                let p1 = heights(x - 1, y);
                let p2 = heights(x - 1, y - 1);
                let p3 = heights(x, y - 1);
                let mut sum = sw(p3);
                for t in [ne(p2), sw(p2), ne(p1), ne(p0), sw(p0)] {
                    sum += t;
                }
                let mean = f64::from(sum) * f64::from(1.0f32 / 6.0);
                let mut v = MAX_SHADE - times_127(mean);
                v += random.jitter(JITTER);
                vertex[x as usize * N + y as usize] = v.clamp(0, MAX_SHADE) as u8;
            }
        }
        let at = |x: i32, y: i32| vertex[inside(x) as usize * N + inside(y) as usize];
        let mut shades = vec![[0u8; 4]; N * N];
        for x in 0..ARRAY_SIZE {
            for y in 0..ARRAY_SIZE {
                let mut s = [at(x, y + 1), at(x, y), at(x + 1, y), at(x + 1, y + 1)];
                // A wall along the tile's far edge in the view darkens the
                // two corners on it (0x4a4b9e): the view record's north
                // edge (0x4a4b85 -> 0x467690, read at 0x4a4b94).
                let [lx, ly] = camera.unrotate_tile([x, y]);
                let bits = lot.levels[0].walls[Lot::cell(lx as usize, ly as usize)].segments;
                if lot::view_segments(bits, rotation) & lot::NORTH != 0 {
                    for c in &mut s[1..3] {
                        *c = (i32::from(*c) + WALL_SHADE).min(MAX_SHADE) as u8;
                    }
                }
                shades[x as usize * N + y as usize] = s;
            }
        }
        // Grass color at a view corner: the four tiles around it
        // (0x49cd43).
        let grass = |x: i32, y: i32| -> i32 {
            let [lx, ly] = camera.unrotate_tile([inside(x), inside(y)]);
            i32::from(lot.grass[Lot::cell(lx as usize, ly as usize)])
        };
        let corner = |x: i32, y: i32| -> u8 {
            let sum = grass(x, y) + grass(x - 1, y) + grass(x - 1, y - 1) + grass(x, y - 1);
            let v = (sum / 4 + 128) * COLORS as i32 / 256;
            v.clamp(0, COLORS as i32 - 1) as u8
        };
        let mut colors = vec![[0u8; 4]; N * N];
        for x in 0..ARRAY_SIZE {
            for y in 0..ARRAY_SIZE {
                colors[x as usize * N + y as usize] = [
                    corner(x, y + 1),
                    corner(x, y),
                    corner(x + 1, y),
                    corner(x + 1, y + 1),
                ];
            }
        }
        // The gates before a tile takes its corners' grass colors
        // (0x49cf02..0x49cf6d). The tile preparation runs on the lot's
        // inner tiles alone, those 1 to the size less 2 from its least
        // view corner ([lot+0x70], [lot+0x78]; 0x49cecc..0x49cefc), the
        // only ones the terrain pass draws. A flagged tile (+0x37c) takes
        // its highlight less 1 at every corner. Else, with +0x8d set, a
        // tile within one of the inner tiles' edge, its place from the
        // least corner at most 1 or at least the size ([lot+0x10]) less 2
        // on either axis, takes color 0 at every corner (0x49cf26..
        // 0x49cf6d).
        let mut forced = Vec::new();
        for x in 0..ARRAY_SIZE {
            for y in 0..ARRAY_SIZE {
                let rel = [x - least[0], y - least[1]];
                if !rel.iter().all(|r| (1..=side - 2).contains(r)) {
                    continue;
                }
                let i = x as usize * N + y as usize;
                let mode = flags.map_or(0, |f| f.forced(i));
                if mode != 0 {
                    if forced.is_empty() {
                        forced = vec![0; N * N];
                    }
                    forced[i] = mode;
                    colors[i] = [mode - 1; 4];
                } else if ground.rimmed() && rel.iter().any(|&r| r <= 1 || r >= side - 2) {
                    colors[i] = [0; 4];
                }
            }
        }
        // Each tile's random offset into the blades: a square map the
        // lot's size on a side (0x49c9c7). A tile reads it by its place
        // from the lot's least view corner, the coordinates this pass runs
        // in (the pool test at 0x47c16d turns them back to the lot's).
        let side = side as usize;
        let mut random = Random(BLADE_SEED);
        let variation: Vec<u32> = (0..side * side).map(|_| random.next() % 0xffff).collect();
        let zoom = camera.zoom.level();
        let mut blades = vec![(0, 0); N * N];
        let mut short = vec![false; N * N];
        // The original works a tile's count out as it draws the tile, and
        // keeps it from tile to tile (0x49d0da to 0x49d215). It draws the
        // tiles in runs along the view's diagonals, x + y rising, x rising
        // along each (0x4ad4bd, 0x4ad8ac), so that is the order here.
        let inner = 1..lot.size as i32 - 1;
        let mut carried = (0, false);
        // Low draws no blade (0x49d0e0), so no tile needs a count.
        let Some((fewest, most, scattered)) = detail.blades() else {
            return Self {
                shades,
                colors,
                blades,
                short,
                scatter: cached_scatter(zoom),
                ground,
                forced,
            };
        };
        for k in 0..2 * ARRAY_SIZE - 1 {
            for x in (k - (ARRAY_SIZE - 1)).max(0)..=k.min(ARRAY_SIZE - 1) {
                let y = k - x;
                let i = x as usize * N + y as usize;
                let [lx, ly] = camera.unrotate_tile([x, y]);
                // A tile off the lot's inner tiles counts nothing and
                // leaves the count as it was (0x49cecc).
                if !inner.contains(&lx) || !inner.contains(&ly) {
                    continue;
                }
                let cell = Lot::cell(lx as usize, ly as usize);
                // A floor grows none (0x49d109), but a floor tile a
                // diagonal wall splits keeps the count of the tile drawn
                // before it, whatever its own grass (0x49d14b). That is
                // how its floorless half shows flat grass beside a porch
                // and a lawn full of blades beside a lawn. The original
                // also gives a pool tile none (0x47c16d); pools are not
                // looked at here.
                let level = &lot.levels[0];
                let (count, sparse) = if level.floors[cell] == 0 {
                    let value = grass(x, y);
                    let (count, sparse) = if value >= DENSE {
                        (most, false)
                    } else if value <= SPARSE {
                        (fewest, true)
                    } else {
                        let count = (most - fewest) * (value - SPARSE) / (DENSE - SPARSE) + fewest;
                        (count, false)
                    };
                    (if zoom == 1 { count / 4 } else { count }, sparse)
                } else if level.walls[cell].segments & 0x30 == 0 {
                    (0, carried.1)
                } else {
                    carried
                };
                carried = (count, sparse);
                short[i] = sparse;
                if count == 0 {
                    continue;
                }
                let (vx, vy) = (x - least[0], y - least[1]);
                if !(0..side as i32).contains(&vx) || !(0..side as i32).contains(&vy) {
                    continue;
                }
                let start =
                    variation[vx as usize * side + vy as usize] % (scattered - count) as u32;
                blades[i] = (count, start as i32);
            }
        }
        Self {
            shades,
            colors,
            blades,
            short,
            scatter: cached_scatter(zoom),
            ground,
            forced,
        }
    }

    /// The highlight a view tile is drawn in: 0 none, else 1 plus the
    /// highlight color ([`TerrainFlags`]).
    pub fn forced(&self, view: [i32; 2]) -> u8 {
        Self::index(view).map_or(0, |i| self.forced.get(i).copied().unwrap_or(0))
    }

    /// The palette a view tile is drawn from: the highlights for a flagged
    /// tile (0x49dad8, 0x49d28b: +0x78 for +0x70), else the ground's.
    pub fn palette(&self, view: [i32; 2]) -> &'static Palette {
        built(self.ground, self.forced(view) != 0)
    }

    pub(crate) fn packed_palette(&self, view: [i32; 2]) -> &'static PackedPalette {
        if self.forced(view) != 0 {
            packed(self.ground, true)
        } else {
            packed_palette(self.ground)
        }
    }

    fn index(view: [i32; 2]) -> Option<usize> {
        let inside = |v: i32| (0..ARRAY_SIZE).contains(&v);
        (inside(view[0]) && inside(view[1])).then(|| view[0] as usize * N + view[1] as usize)
    }

    /// The shades and grass colors of a view tile.
    pub fn tile(&self, view: [i32; 2]) -> Option<([u8; 4], [u8; 4])> {
        Self::index(view).map(|i| (self.shades[i], self.colors[i]))
    }

    /// Pre-fetched tile blade parameters (`count`, `start`, `is_short`, `tallest`)
    /// so per-column rasterization avoids repeating index lookups.
    #[inline]
    pub(crate) fn tile_blade_info(
        &self,
        view: [i32; 2],
        zoom: u32,
    ) -> Option<(i32, i32, bool, i32)> {
        let i = Self::index(view)?;
        let (count, start) = self.blades[i];
        // A flagged tile draws no blades (0x49d8fb), though it keeps its
        // count for the tiles after it.
        if count == 0 || self.forced(view) != 0 {
            return None;
        }
        let is_short = self.short[i];
        let tallest = BLADE_HEIGHT[zoom.clamp(1, 3) as usize];
        let max_h = if is_short {
            (tallest - 1).max(1)
        } else {
            tallest
        };
        Some((count, start, is_short, max_h))
    }

    /// Zero-allocation band-culled visitor for the blades of one column
    /// (`index` 0 at the left) overlapping `[band_y0, band_y1)`, passing
    /// `(bx, top, bottom, packed_rgb)` to `visit`.
    ///
    /// Rejects off-band columns before `select()` and rejects off-band blades
    /// before `f64` conversion, shade/color interpolation, and palette lookup
    /// while preserving exact rank order.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn for_each_blade_in_band(
        &self,
        info: (i32, i32, bool, i32),
        palette: &'static PackedPalette,
        column: &Column,
        index: usize,
        clip_bottom: i32,
        band_y0: i32,
        band_y1: i32,
        mut visit: impl FnMut(i32, i32, i32, u32),
    ) {
        let (count, start, is_short, max_h) = info;
        if column.height < 1 || count == 0 || clip_bottom <= band_y0 || band_y0 >= band_y1 {
            return;
        }
        let col_top = column.y.saturating_sub(max_h - 1).max(0);
        let col_bottom = column
            .y
            .saturating_add(column.height - 1)
            .min(clip_bottom - 1);
        if col_bottom < band_y0 || col_top >= band_y1 {
            return;
        }
        let Some(list) = self.scatter.get(index) else {
            return;
        };
        if list.is_empty() {
            return;
        }
        let lo = select(list, start, 0);
        let hi = select(list, start + count, lo);
        let col_h = f64::from(column.height);
        let min_dy = (i64::from(band_y0) - i64::from(column.y)).max(0);
        let max_dy_excl = i64::from(band_y1) - i64::from(column.y) + i64::from(max_h - 1);
        if max_dy_excl <= min_dy {
            return;
        }
        let min_down = if min_dy <= 0 {
            0.0f32
        } else {
            ((min_dy as f64 / col_h) as f32).next_down().max(0.0)
        };
        let max_down = if max_dy_excl >= i64::from(column.height) {
            f32::INFINITY
        } else {
            ((max_dy_excl as f64 / col_h) as f32).next_up()
        };
        let clip_last = clip_bottom - 1;
        for b in &list[lo..hi] {
            if b.down < min_down || b.down > max_down {
                continue;
            }
            let dy = (col_h * f64::from(b.down)).trunc() as i32;
            let mut height = i32::from(b.height);
            if is_short {
                height = (height - 1).max(1);
            }
            let foot = column.y.saturating_add(dy);
            let top = foot.saturating_sub(height - 1).max(0);
            let bottom = foot.min(clip_last);
            if bottom < band_y0 || top >= band_y1 {
                continue;
            }
            let t = (step(column.shade, dy) >> 8) + i64::from(b.shade());
            let s = step(column.color, dy) >> 8;
            let t = t.clamp(0, i64::from(MAX_SHADE)) as usize;
            let s = s.clamp(0, COLORS as i64 - 1) as usize;
            visit(
                column.x.saturating_add(b.dx()),
                top,
                bottom,
                palette[s][t][0],
            );
        }
    }

    /// The blades a view tile draws in one of its columns (`index` 0 at
    /// the left): each blade's screen x, its foot row, its height and its
    /// 5-6-5 color.
    pub fn blades(
        &self,
        view: [i32; 2],
        column: &Column,
        index: usize,
    ) -> Vec<(i32, i32, i32, u16)> {
        let Some(i) = Self::index(view) else {
            return Vec::new();
        };
        let (count, start) = self.blades[i];
        let Some(list) = self.scatter.get(index) else {
            return Vec::new();
        };
        if column.height < 1 || count == 0 || list.is_empty() || self.forced(view) != 0 {
            return Vec::new();
        }
        let lo = select(list, start, 0);
        let hi = select(list, start + count, lo);
        let palette = palette_of(self.ground);
        list[lo..hi]
            .iter()
            .map(|b| {
                let dy = (f64::from(column.height) * f64::from(b.down)).trunc() as i32;
                let mut height = i32::from(b.height);
                if self.short[i] {
                    height = (height - 1).max(1);
                }
                let t = (step(column.shade, dy) >> 8) + i64::from(b.shade());
                let s = step(column.color, dy) >> 8;
                let t = t.clamp(0, i64::from(MAX_SHADE)) as usize;
                let s = s.clamp(0, COLORS as i64 - 1) as usize;
                let (x, foot) = (column.x.saturating_add(b.dx()), column.y.saturating_add(dy));
                (x, foot, height, palette[s][t][0])
            })
            .collect()
    }
}

pub(crate) type PackedBlock = [u32; 8];
pub(crate) type PackedPalette = [[PackedBlock; SHADES]; COLORS];

/// Pre-packed `0x00RRGGBB` copy of [`palette_of`] so grass drawing avoids
/// per-pixel 5-6-5 unpacking and `pack_rgb` shifts.
pub(crate) fn packed_palette(ground: Ground) -> &'static PackedPalette {
    packed(ground, false)
}

fn packed(ground: Ground, highlight: bool) -> &'static PackedPalette {
    static PACKED: [OnceLock<Box<PackedPalette>>; 2 * GROUNDS] =
        [const { OnceLock::new() }; 2 * GROUNDS];
    PACKED[ground.index() + usize::from(highlight) * GROUNDS].get_or_init(|| {
        let src = built(ground, highlight);
        let mut out = Box::new([[[0u32; 8]; SHADES]; COLORS]);
        for (dst_c, src_c) in out.iter_mut().zip(src.iter()) {
            for (dst_s, src_s) in dst_c.iter_mut().zip(src_c.iter()) {
                for (dst_p, &src_p) in dst_s.iter_mut().zip(src_s.iter()) {
                    *dst_p = crate::canvas::pack_rgb(widen(src_p));
                }
            }
        }
        out
    })
}

/// One four-pixel column of a tile: its screen position, its row count,
/// and the shade and grass color at its top with their steps per row, in
/// 256ths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Column {
    pub x: i32,
    pub y: i32,
    pub height: i32,
    pub shade: [i32; 2],
    pub color: [i32; 2],
}

/// Zero-allocation visitor producing the exact same columns in the exact same
/// order as [`columns`].
pub(crate) fn for_each_column(
    left: i32,
    bottom: i32,
    heights: [u8; 4],
    shades: [u8; 4],
    colors: [u8; 4],
    zoom: u32,
    mut visit: impl FnMut(Column),
) {
    // Nothing this far off any screen is drawn; skipping it keeps the
    // arithmetic below in range.
    const FAR: i32 = 1 << 24;
    if !(-FAR..FAR).contains(&left) || !(-FAR..FAR).contains(&bottom) {
        return;
    }
    let zoom = zoom.clamp(1, 3);
    let h = heights.map(i32::from);
    let t = shades.map(i32::from);
    let a = colors.map(i32::from);
    let width = 16i32 << zoom;
    let half = width / 2;
    let shift = zoom + 1;
    let step = |x: i32, z: i32| ((x - z) * 256) >> shift;
    let gradient = |top: i32, bottom: i32, n: i32| [top, (bottom - top) / n];
    let (mut shade, mut color) = ([0, 0], [0, 0]);
    // Left half, from the left corner toward the top and bottom ones.
    let slope = h[1] - h[3] + 4;
    let dy = h[1] - h[0] + 2;
    let mut height = h[0] - h[3] + 2;
    let mut y = bottom - (h[0] << shift);
    let (tu, tl, au, al) = (
        step(t[1], t[0]),
        step(t[3], t[0]),
        step(a[1], a[0]),
        step(a[3], a[0]),
    );
    let mut tv = [t[0] * 256, t[0] * 256];
    let mut av = [a[0] * 256, a[0] * 256];
    let mut x = 0;
    while x < half {
        if height != 0 {
            shade = gradient(tv[0], tv[1], height);
            color = gradient(av[0], av[1], height);
        }
        visit(Column {
            x: left + x,
            y,
            height,
            shade,
            color,
        });
        x += 4;
        y -= dy;
        height += slope;
        tv = [tv[0] + tu, tv[1] + tl];
        av = [av[0] + au, av[1] + al];
    }
    // Right half, from the right corner back toward the middle.
    let dy = h[1] - h[2] + 2;
    let mut height = h[2] - h[3] + 2;
    let mut y = bottom - (h[2] << shift);
    let (tu, tl, au, al) = (
        step(t[1], t[2]),
        step(t[3], t[2]),
        step(a[1], a[2]),
        step(a[3], a[2]),
    );
    let mut tv = [t[2] * 256, t[2] * 256];
    let mut av = [a[2] * 256, a[2] * 256];
    let mut x = width - 4;
    while x >= half {
        tv = [tv[0] + tu, tv[1] + tl];
        av = [av[0] + au, av[1] + al];
        if height != 0 {
            shade = gradient(tv[0], tv[1], height);
            color = gradient(av[0], av[1], height);
        }
        visit(Column {
            x: left + x,
            y,
            height,
            shade,
            color,
        });
        x -= 4;
        y -= dy;
        height += slope;
    }
}

/// The columns of a tile (0x49dacd, without clipping). `left` is the
/// screen x of its left corner and `bottom` the row its columns start
/// from at height 0; `heights` are its corners' terrain heights, `shades`
/// and `colors` its corner values, all in the view corner order.
pub fn columns(
    left: i32,
    bottom: i32,
    heights: [u8; 4],
    shades: [u8; 4],
    colors: [u8; 4],
    zoom: u32,
) -> Vec<Column> {
    let mut out = Vec::with_capacity(((16i32 << zoom.clamp(1, 3)) / 4) as usize);
    for_each_column(left, bottom, heights, shades, colors, zoom, |c| out.push(c));
    out
}

impl Column {
    /// Clips this column vertically to `[top, bottom)`, as `0x49dacd` does
    /// before calling `0x49da21` (`0x49dcd3`–`0x49dd1f` on the left half,
    /// `0x49dee0`–`0x49df2e` on the right). Blades (`0x49d79d`) still use
    /// the unclipped column; the column fill advances `shade` and `color`
    /// across any rows cut off the top and takes `0x49da21`'s initial dither
    /// parity from the clipped `(y + height) & 1` (`0x49da59`).
    pub fn clipped(&self, top: i32, bottom: i32) -> Self {
        let mut y = self.y;
        let mut height = self.height;
        let mut shade = self.shade;
        let mut color = self.color;
        if y < top {
            let skip = i64::from(top) - i64::from(y);
            height =
                (i64::from(height) - skip).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            shade[0] = (i64::from(shade[0]) + i64::from(shade[1]) * skip)
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            color[0] = (i64::from(color[0]) + i64::from(color[1]) * skip)
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            y = top;
        }
        if i64::from(y) + i64::from(height) > i64::from(bottom) {
            height = (i64::from(bottom) - i64::from(y))
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        }
        Self {
            x: self.x,
            y,
            height,
            shade,
            color,
        }
    }

    /// Visits the column's pre-packed `0x00RRGGBB` pixel spans on `palette`
    /// restricted to screen rows `[band_y0, band_y1)`, preserving the exact
    /// unbanded dither parity `(self.y + self.height + row) & 1`.
    #[inline]
    pub(crate) fn for_each_row_packed_in_band(
        &self,
        palette: &'static PackedPalette,
        band_y0: i32,
        band_y1: i32,
        mut visit: impl FnMut(i32, [u32; 4]),
    ) {
        let height = self.height.max(0);
        let start = (i64::from(band_y0) - i64::from(self.y)).clamp(0, i64::from(height)) as i32;
        let stop = (i64::from(band_y1) - i64::from(self.y))
            .clamp(i64::from(start), i64::from(height)) as i32;
        if start >= stop {
            return;
        }
        let end = i64::from(self.y) + i64::from(height);
        let mut shade_acc = step(self.shade, start);
        let mut color_acc = step(self.color, start);
        let shade_step = i64::from(self.shade[1]);
        let color_step = i64::from(self.color[1]);
        let mut parity = ((end + i64::from(start)) & 1) as usize;
        for row in start..stop {
            let t = (shade_acc >> 8).clamp(0, i64::from(MAX_SHADE)) as usize;
            let s = (color_acc >> 8).clamp(0, COLORS as i64 - 1) as usize;
            let block = &palette[s][t];
            let base = parity * 4;
            visit(
                self.y.saturating_add(row),
                [
                    block[base],
                    block[base + 1],
                    block[base + 2],
                    block[base + 3],
                ],
            );
            shade_acc += shade_step;
            color_acc += color_step;
            parity ^= 1;
        }
    }

    /// The column's pixels on the ordinary grass, top to bottom: each
    /// row's screen y and its four 5-6-5 pixels.
    pub fn rows(&self) -> impl Iterator<Item = (i32, [u16; 4])> + '_ {
        self.rows_on(Ground::Grass)
    }

    /// The column's pixels on `ground`, as [`Column::rows`].
    pub fn rows_on(&self, ground: Ground) -> impl Iterator<Item = (i32, [u16; 4])> + '_ {
        let palette = palette_of(ground);
        let end = i64::from(self.y) + i64::from(self.height);
        (0..self.height.max(0)).map(move |row| {
            let t = step(self.shade, row) >> 8;
            let s = step(self.color, row) >> 8;
            let t = t.clamp(0, i64::from(MAX_SHADE)) as usize;
            let s = s.clamp(0, COLORS as i64 - 1) as usize;
            let parity = ((end + i64::from(row)) & 1) as usize;
            let block = &palette[s][t];
            let mut px = [0; 4];
            px.copy_from_slice(&block[parity * 4..parity * 4 + 4]);
            (self.y.saturating_add(row), px)
        })
    }
}

/// A value and its step per row, `rows` rows on, without overflow.
fn step([value, per_row]: [i32; 2], rows: i32) -> i64 {
    i64::from(value) + i64::from(per_row) * i64::from(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_runs_from_light_to_dark_with_lighter_dither() {
        let p = palette();
        // Shade 0 of the greenest color: light green, the dither columns
        // extrapolated lighter.
        let b = p[31][0];
        assert_eq!(b[0], rgb565(LIGHT_GREEN));
        assert_eq!(b[2], b[0]);
        assert_eq!(b[1], b[6]);
        assert_eq!(b[3], b[4]);
        // The last shade sits one 128th short of dark.
        let last = p[0][127][0];
        assert_eq!(last, rgb565(blend(LIGHT_BROWN, DARK_BROWN, 127.0 / 128.0)));
    }

    #[test]
    fn the_day_sun_is_the_setters_float_not_the_constructors() {
        // The setter's π/10 is 0x3ea0d97c; the constructor stores 9 ulps
        // less. A vertex ringed by these slopes is shade 88 with the
        // setter's float and would be 87 with the constructor's.
        let shade = |table: [[f32; 11]; 11]| {
            let slopes = [(-5, -1), (-3, 1), (-2, -2), (-2, -3), (-5, -3), (-5, 3)];
            let sum: f32 = slopes.iter().map(|&(a, b)| lookup(&table, a, b)).sum();
            MAX_SHADE - times_127(f64::from(sum) * f64::from(1.0f32 / 6.0))
        };
        assert_eq!(latitude(0).to_bits(), 0x3ea0_d97c);
        assert_eq!(shade(light_table()), 88);
        assert_eq!(shade(light_table_at(f32::from_bits(0x3ea0_d973))), 87);
    }

    #[test]
    fn the_sun_sinks_after_dark_and_darkens_flat_grass() {
        // The setter's floats: tenths of the float π, rounded to f32.
        assert_eq!(latitude(1).to_bits(), 0x3f20_d97c);
        assert_eq!(latitude(3).to_bits(), 0x3f20_d97c);
        assert_eq!(latitude(2).to_bits(), 0x3f71_463a);
        assert_eq!(latitude(4), 0.0);
        // Flat ground, before the jitter: shade 13 by day, 84 at night
        // (the original's 12:24 AM grass shows shades 82 to 85 of the
        // palette, undimmed).
        let flat = |time_of_day| {
            let table = light_table_at(latitude(time_of_day));
            MAX_SHADE - times_127(f64::from(lookup(&table, 0, 0)))
        };
        assert_eq!(flat(0), 13);
        assert_eq!(flat(1), 44);
        assert_eq!(flat(2), 84);
    }

    #[test]
    fn random_matches_the_original_generator() {
        let mut r = Random(1);
        let a = r.next();
        assert_eq!(r.0, 0x41c6_4e6d + 0x3039);
        assert_eq!(a, ((0x41c6_4e6du64 + 0x3039) >> 16) as u32);
        // Bits above 32 of the product reach the result.
        let mut r = Random(0xffff_ffff);
        let p = 0xffff_ffffu64 * 0x41c6_4e6d + 0x3039;
        assert_eq!(r.next(), (p >> 16) as u32);
    }

    #[test]
    fn flat_ground_is_evenly_lit_and_a_flat_tile_has_diamond_columns() {
        let table = light_table();
        let flat = lookup(&table, 0, 0);
        // cos² of the sun's angle from the zenith, π/10.
        let cos = libm::cos(std::f64::consts::PI / 10.0);
        assert!((f64::from(flat) - cos * cos).abs() < 1e-6);
        assert_eq!(times_127(0.5), 63);
        assert_eq!(times_127(1.0), 127);
        let c = columns(0, 100, [0; 4], [10; 4], [31; 4], 1);
        assert_eq!(c.len(), 8);
        assert_eq!(
            c.iter().map(|c| (c.x, c.y, c.height)).collect::<Vec<_>>(),
            [
                (0, 100, 2),
                (4, 98, 6),
                (8, 96, 10),
                (12, 94, 14),
                (28, 100, 2),
                (24, 98, 6),
                (20, 96, 10),
                (16, 94, 14)
            ]
        );
        assert!(c.iter().all(|c| c.shade == [10 * 256, 0]));
    }

    fn lot(size: usize, grass: i8) -> Lot {
        let full = lot::FULL * lot::FULL;
        let level = || lot::Level {
            floors: vec![0; full],
            walls: vec![lot::WallCell::default(); full],
            rooms: None,
        };
        Lot {
            size,
            heights: vec![[0; 4]; full],
            grass: vec![grass; full],
            pool: vec![0xff; full],
            water: vec![0xff; full],
            levels: [level(), level()],
            outdoor_rooms: Default::default(),
            room_lights: Default::default(),
            room_fractions: Default::default(),
            outdoor_light: None,
            time_of_day: 0,
            house: 0,
            halves: Default::default(),
            lamps: Default::default(),
            floor_rotation: 0,
        }
    }

    fn camera(zoom: crate::Zoom) -> Camera {
        Camera {
            zoom,
            rotation: 0,
            level: 1,
            origin: [0, 0],
            walls: crate::Walls::Up,
            focus: crate::Focus::default(),
        }
    }

    #[test]
    fn blades_are_scattered_over_a_tile_in_rank_order() {
        for zoom in 1..=3 {
            let lists = scatter(zoom);
            assert_eq!(lists.len(), (16 << zoom) / 4);
            assert_eq!(lists.iter().map(Vec::len).sum::<usize>(), 4800);
            for list in &lists {
                assert!(list.windows(2).all(|w| w[0].rank < w[1].rank));
                assert!(
                    list.iter()
                        .all(|b| (0..4).contains(&b.dx()) && (0.0..=1.0).contains(&b.down))
                );
                assert!(list.iter().all(|b| (0..=60).contains(&b.shade())));
            }
            let tallest = lists.iter().flatten().map(|b| i32::from(b.height)).max();
            assert_eq!(tallest, Some(if zoom == 3 { 4 } else { 1 }));
        }
        // The window search lands on the last rank below the threshold.
        let list = &scatter(1)[0];
        let at = select(list, 1000, 0);
        assert!(i32::from(list[at].rank) < 1000 && i32::from(list[at + 1].rank) >= 1000);
    }

    #[test]
    fn a_tile_grows_blades_by_its_grass_and_the_lot_size_moves_them() {
        // Green grass grows the most blades, a quarter of them at far zoom.
        let far = Grass::new(&lot(64, 100), &camera(crate::Zoom::Far));
        let near = Grass::new(&lot(64, 100), &camera(crate::Zoom::Near));
        assert_eq!(far.blades[10 * N + 10].0, 300);
        assert_eq!(near.blades[10 * N + 10].0, 1200);
        // Brown grass the fewest, and midway between them midway.
        let brown = Grass::new(&lot(64, -100), &camera(crate::Zoom::Near));
        assert_eq!(brown.blades[10 * N + 10].0, 500);
        assert!(brown.short[10 * N + 10]);
        let middle = Grass::new(&lot(64, 6), &camera(crate::Zoom::Near));
        assert_eq!(middle.blades[10 * N + 10].0, 850);
        // The random map is the lot's size on a side: on a smaller lot a
        // tile reads the entry a tile of a larger lot reads elsewhere
        // (entry 2 * 52 + 3 is 64 + 43), and tiles off the lot, or on its
        // edge, grow none.
        let small = Grass::new(&lot(52, 100), &camera(crate::Zoom::Near));
        assert_eq!(small.blades[2 * N + 3].1, near.blades[N + 43].1);
        assert_ne!(small.blades[2 * N + 3], near.blades[2 * N + 3]);
        assert_eq!(small.blades[52 * N].0, 0);
        assert_eq!(near.blades[0].0, 0);
        assert_eq!(near.blades[63 * N + 10].0, 0);
        // A floor grows none.
        let mut floored = lot(64, 100);
        floored.levels[0].floors[Lot::cell(10, 10)] = 1;
        let floored = Grass::new(&floored, &camera(crate::Zoom::Near));
        assert_eq!(floored.blades[10 * N + 10].0, 0);
    }

    /// High grows what the grass grew before Terrain Detail was wired:
    /// the fingerprints of each tile's blades, short flags, shades, colors
    /// and the scatter were taken with the code before the change.
    #[test]
    fn high_terrain_detail_is_the_grass_as_it_was() {
        const BEFORE: [(crate::Zoom, i8, u64); 9] = [
            (crate::Zoom::Far, 100, 0x8918_fb29_1027_29af),
            (crate::Zoom::Far, 6, 0x392a_c654_4c6c_fa39),
            (crate::Zoom::Far, -100, 0x4b9f_6e06_50ca_974d),
            (crate::Zoom::Medium, 100, 0x1377_d6a5_6427_4b0a),
            (crate::Zoom::Medium, 6, 0x7bcd_dc47_6d02_05b6),
            (crate::Zoom::Medium, -100, 0xa5a2_7d1b_73e3_74b4),
            (crate::Zoom::Near, 100, 0x280c_6867_9181_c5a4),
            (crate::Zoom::Near, 6, 0x452f_16bd_46b5_3ea8),
            (crate::Zoom::Near, -100, 0x82f7_d499_7244_4922),
        ];
        let fingerprint = |g: &Grass| {
            let text = format!(
                "{:?}{:?}{:?}{:?}{:?}",
                g.blades, g.short, g.shades, g.colors, g.scatter
            );
            text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
            })
        };
        for (zoom, value, before) in BEFORE {
            let lot = lot(64, value);
            let high = Grass::with_detail(&lot, &camera(zoom), TerrainDetail::High);
            assert_eq!(fingerprint(&high), before, "{zoom:?} {value}");
            assert_eq!(fingerprint(&Grass::new(&lot, &camera(zoom))), before);
        }
        assert_eq!(TerrainDetail::default(), TerrainDetail::High);
    }

    #[test]
    fn medium_terrain_detail_grows_fewer_blades_from_highs_first_3200() {
        // 300 to 800 a tile (0x49c314 with 1), a quarter at far zoom.
        let tile = 10 * N + 10;
        let near = |value| {
            let lot = lot(64, value);
            Grass::with_detail(&lot, &camera(crate::Zoom::Near), TerrainDetail::Medium)
        };
        assert_eq!(near(100).blades[tile].0, 800);
        assert_eq!(near(-100).blades[tile].0, 300);
        assert!(near(-100).short[tile]);
        assert_eq!(near(6).blades[tile].0, 550);
        let far = Grass::with_detail(
            &lot(64, 100),
            &camera(crate::Zoom::Far),
            TerrainDetail::Medium,
        );
        assert_eq!(far.blades[tile].0, 200);
        // Every tile starts its blades within the 3200 the original
        // scatters at Medium (0x49dfbd: max(800 × 4, 500)), and those are
        // High's first 3200, so the High scatter draws them.
        for value in [100, 6, -100] {
            let grass = near(value);
            for &(count, start) in &grass.blades {
                assert!(count == 0 || (start >= 0 && start + count < 3200));
            }
        }
        for zoom in 1..=3 {
            let medium = scatter_of(zoom, 3200);
            let high = scatter(zoom);
            assert_eq!(medium.len(), high.len());
            for (m, h) in medium.iter().zip(&high) {
                let prefix: Vec<Blade> = h.iter().copied().filter(|b| b.rank < 3200).collect();
                assert_eq!(m, &prefix);
            }
        }
        // And the same random offsets as High: only the modulus differs.
        let high = Grass::new(&lot(64, 100), &camera(crate::Zoom::Near));
        let medium = near(100);
        assert_ne!(high.blades[tile], medium.blades[tile]);
    }

    #[test]
    fn low_terrain_detail_grows_no_blades() {
        for zoom in [crate::Zoom::Far, crate::Zoom::Medium, crate::Zoom::Near] {
            let lot = lot(64, 100);
            let low = Grass::with_detail(&lot, &camera(zoom), TerrainDetail::Low);
            let high = Grass::new(&lot, &camera(zoom));
            assert!(low.blades.iter().all(|&(count, _)| count == 0));
            assert_eq!(low.shades, high.shades);
            assert_eq!(low.colors, high.colors);
            let column = Column {
                x: 0,
                y: 0,
                height: 8,
                shade: [0, 0],
                color: [0, 0],
            };
            assert!(low.blades([10, 10], &column, 0).is_empty());
            assert!(low.tile_blade_info([10, 10], zoom.level()).is_none());
        }
    }

    #[test]
    fn a_split_floor_tile_keeps_the_count_of_the_tile_drawn_before_it() {
        // Tile (10, 10) has a floor split by a diagonal wall. The tile
        // drawn before it is (9, 11), on the same view diagonal.
        let split = |before_floored: bool, grass: i8| {
            let mut lot = lot(64, grass);
            let level = &mut lot.levels[0];
            level.floors[Lot::cell(10, 10)] = lot::SPLIT_FLOOR;
            level.walls[Lot::cell(10, 10)].segments = lot::DESCENDING;
            if before_floored {
                level.floors[Lot::cell(9, 11)] = 1;
            }
            Grass::new(&lot, &camera(crate::Zoom::Near))
        };
        assert_eq!(split(false, 100).blades[10 * N + 10].0, 1200);
        assert_eq!(split(false, -100).blades[10 * N + 10].0, 500);
        assert!(split(false, -100).short[10 * N + 10]);
        // Beside a floor it grows none, though its own grass is green.
        assert_eq!(split(true, 100).blades[10 * N + 10].0, 0);
        // A floor tile without a diagonal grows none either way.
        let mut plain = lot(64, 100);
        plain.levels[0].floors[Lot::cell(10, 10)] = 1;
        assert_eq!(
            Grass::new(&plain, &camera(crate::Zoom::Near)).blades[10 * N + 10].0,
            0
        );
    }

    #[test]
    fn a_turned_small_lot_shades_every_tile_it_draws() {
        let small = lot(52, 0);
        for rotation in 0..4 {
            let camera = Camera {
                rotation,
                ..camera(crate::Zoom::Far)
            };
            let grass = Grass::new(&small, &camera);
            for x in 1..51 {
                for y in 1..51 {
                    let view = camera.rotate_tile([x, y]);
                    let (shades, _) = grass.tile(view).unwrap_or_default();
                    // Flat ground: 127 less 127 cos² of the sun's angle
                    // from the zenith, within two shades of jitter. The sun
                    // does not move when the camera turns.
                    let flat = 13;
                    assert!(
                        shades.iter().all(|&s| (i32::from(s) - flat).abs() <= 2),
                        "{rotation} {view:?} {shades:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn columns_far_off_screen_or_at_the_edge_of_i32_do_not_panic() {
        assert!(columns(0, i32::MAX - 10, [0; 4], [10; 4], [31; 4], 1).is_empty());
        assert!(columns(i32::MIN, 0, [255; 4], [10; 4], [31; 4], 99).is_empty());
        let wild = Column {
            x: i32::MAX,
            y: i32::MAX - 1,
            height: 40,
            shade: [i32::MAX; 2],
            color: [i32::MIN; 2],
        };
        assert_eq!(wild.rows().count(), 40);
        assert!(wild.rows().all(|(y, _)| y == i32::MAX || y == i32::MAX - 1));
        let grass = Grass::new(&lot(64, 100), &camera(crate::Zoom::Near));
        for (index, column) in [wild].iter().cycle().take(16).enumerate() {
            let _ = grass.blades([10, 10], column, index);
        }
    }

    #[test]
    fn column_clipping_advances_gradients_and_updates_dither_parity() {
        // A column starting at an odd negative y (-3) with height 10 has
        // unclipped rows 0..10 and end = 7 (odd). Clipping to [0, 600)
        // skips 3 rows: shade and color advance by 3 steps, and the first
        // drawn row (y = 0) gets parity (0 + 7) & 1 = 1 (matching 0x49da59),
        // not the unclipped row 3's parity (7 + 3) & 1 = 0.
        let col = Column {
            x: 16,
            y: -3,
            height: 10,
            shade: [20 * 256, 256],
            color: [10 * 256, 256],
        };
        let top_clipped = col.clipped(0, 600);
        assert_eq!(top_clipped.y, 0);
        assert_eq!(top_clipped.height, 7);
        assert_eq!(top_clipped.shade, [23 * 256, 256]);
        assert_eq!(top_clipped.color, [13 * 256, 256]);
        let unclipped_at_0 = col.rows().find(|&(y, _)| y == 0).unwrap().1;
        let clipped_at_0 = top_clipped.rows().next().unwrap().1;
        // Same shade/color block, opposite dither row because skip (3) is odd.
        let block = palette()[13][23];
        assert_eq!(unclipped_at_0, block[0..4]);
        assert_eq!(clipped_at_0, block[4..8]);

        // Even top clip (-4) keeps the same dither row as the unclipped column.
        let even = Column { y: -4, ..col };
        let even_clipped = even.clipped(0, 600);
        assert_eq!(
            even_clipped.rows().next().unwrap().1,
            even.rows().find(|&(y, _)| y == 0).unwrap().1
        );

        // Clipping at an even bottom (600) changes an odd unclipped end
        // (595 + 10 = 605) to even (600), flipping parity at every row.
        let bottom = Column {
            x: 16,
            y: 595,
            height: 10,
            shade: [20 * 256, 0],
            color: [10 * 256, 0],
        };
        let bottom_clipped = bottom.clipped(0, 600);
        assert_eq!(bottom_clipped.y, 595);
        assert_eq!(bottom_clipped.height, 5);
        let b = palette()[10][20];
        assert_eq!(bottom.rows().next().unwrap().1, b[4..8]);
        assert_eq!(bottom_clipped.rows().next().unwrap().1, b[0..4]);

        // Wholly off-screen columns draw no rows.
        assert_eq!(col.clipped(20, 600).rows().count(), 0);
        assert_eq!(bottom.clipped(0, 590).rows().count(), 0);
    }

    #[test]
    fn a_lots_house_number_picks_its_ground() {
        // The ranges as 0x4c4648 tests them, sand first.
        for (house, day, night) in [
            (27, Ground::Grass, Ground::Grass),
            (28, Ground::Sand, Ground::SandAfterDark),
            (29, Ground::Sand, Ground::SandAfterDark),
            (30, Ground::Grass, Ground::Grass),
            (39, Ground::Grass, Ground::Grass),
            (40, Ground::Snow, Ground::SnowAfterDark),
            (42, Ground::Snow, Ground::SnowAfterDark),
            (43, Ground::Grass, Ground::Grass),
            (45, Ground::Grass, Ground::Grass),
            (46, Ground::Sand, Ground::SandAfterDark),
            (48, Ground::Sand, Ground::SandAfterDark),
            (49, Ground::Grass, Ground::Grass),
            (89, Ground::Grass, Ground::Grass),
            (90, Ground::Dim, Ground::Dim),
            (94, Ground::Dim, Ground::Dim),
            (95, Ground::Autumn, Ground::Autumn),
            (96, Ground::Autumn, Ground::Autumn),
            (97, Ground::Grass, Ground::Grass),
            (98, Ground::Grass, Ground::Grass),
            (99, Ground::Blue, Ground::Blue),
            (100, Ground::Grass, Ground::Grass),
            (5, Ground::Grass, Ground::Grass),
        ] {
            assert_eq!(Ground::of(house, 0), day, "{house}");
            // Dusk, night and dawn all count as after dark.
            for time in 1..=3 {
                assert_eq!(Ground::of(house, time), night, "{house} {time}");
            }
        }
    }

    #[test]
    fn a_grounds_palette_runs_between_its_ends() {
        assert_eq!(palette(), palette_of(Ground::Grass));
        for ground in [
            Ground::Grass,
            Ground::Sand,
            Ground::SandAfterDark,
            Ground::Snow,
            Ground::SnowAfterDark,
            Ground::Autumn,
            Ground::Dim,
            Ground::Blue,
        ] {
            let [light_green, _, light_brown, _] = ground.ends();
            let p = palette_of(ground);
            assert_eq!(p[31][0][0], rgb565(light_green), "{ground:?}");
            assert_eq!(p[0][0][0], rgb565(light_brown), "{ground:?}");
            let packed = packed_palette(ground);
            assert_eq!(
                packed[17][40][3],
                crate::canvas::pack_rgb(widen(p[17][40][3])),
                "{ground:?}"
            );
        }
        // Autumn's ends (0x49e3f3): the greenest dark end is 0x683c20 one
        // 128th short, the brownest light end 0x754b28.
        let autumn = palette_of(Ground::Autumn);
        assert_eq!(
            autumn[31][SHADES - 1][0],
            rgb565(blend(0x907a38, 0x683c20, 127.0 / 128.0))
        );
        assert_eq!(autumn[0][0][0], rgb565(0x754b28));
        assert_ne!(autumn[16][64], palette()[16][64]);
    }

    #[test]
    fn only_the_flagged_presets_move_the_sun() {
        let tenth = |t: f64| (f64::from(std::f32::consts::PI) * t) as f32;
        for time in -1..=4 {
            for ground in [Ground::Grass, Ground::Sand, Ground::Snow, Ground::Autumn] {
                assert_eq!(ground.latitude(time), latitude(time));
            }
            assert_eq!(Ground::Blue.latitude(time), tenth(0.1));
        }
        assert_eq!(Ground::Dim.latitude(0), tenth(0.1));
        assert_eq!(Ground::Dim.latitude(1), tenth(0.15));
        assert_eq!(Ground::Dim.latitude(2), tenth(0.2));
        assert_eq!(Ground::Dim.latitude(3), tenth(0.15));
        assert_eq!(Ground::Dim.latitude(4), 0.0);
        assert_eq!(Ground::Dim.latitude(-1), 0.0);
        assert_eq!(latitude(2), tenth(0.3));
    }

    #[test]
    fn the_grass_takes_its_lots_ground() {
        let mut autumn = lot(64, 100);
        autumn.house = 96;
        let grass = Grass::new(&autumn, &camera(crate::Zoom::Far));
        assert_eq!(grass.ground, Ground::Autumn);
        let column = Column {
            x: 0,
            y: 0,
            height: 2,
            shade: [20 * 256, 0],
            color: [10 * 256, 0],
        };
        let rows: Vec<_> = column.rows_on(Ground::Autumn).collect();
        assert_eq!(rows[0].1, palette_of(Ground::Autumn)[10][20][0..4]);
        let mut packed = Vec::new();
        column.for_each_row_packed_in_band(packed_palette(Ground::Autumn), 0, 2, |y, px| {
            packed.push((y, px));
        });
        assert_eq!(packed[0].1[0], crate::canvas::pack_rgb(widen(rows[0].1[0])));
        assert_ne!(column.rows().next(), rows.first().copied());
    }

    /// The color every corner of a view tile takes, if they agree.
    fn flat_color(grass: &Grass, view: [i32; 2]) -> Option<u8> {
        let (_, colors) = grass.tile(view)?;
        colors.iter().all(|&c| c == colors[0]).then_some(colors[0])
    }

    #[test]
    fn the_blue_presets_rim_tiles_take_color_0_and_the_others_do_not() {
        // Grass 100 is color 28 at every corner.
        let mut blue = lot(52, 100);
        blue.house = 99;
        let plain = lot(52, 100);
        for rotation in 0..4u8 {
            let mut cam = camera(crate::Zoom::Far);
            cam.rotation = rotation;
            let rimmed = Grass::new(&blue, &cam);
            let ordinary = Grass::new(&plain, &cam);
            assert_eq!(rimmed.ground, Ground::Blue);
            for x in 0..52 {
                for y in 0..52 {
                    let view = cam.rotate_tile([x, y]);
                    let inner = (1..=50).contains(&x) && (1..=50).contains(&y);
                    let rim = [x, y].iter().any(|&v| v == 1 || v == 50);
                    let want = if inner && rim { 0 } else { 28 };
                    assert_eq!(flat_color(&rimmed, view), Some(want), "{rotation} {x} {y}");
                    assert_eq!(flat_color(&ordinary, view), Some(28), "{rotation} {x} {y}");
                }
            }
            // The rim changes colors alone: shades and blades stay.
            assert_eq!(rimmed.shades, ordinary.shades);
            assert_eq!(rimmed.blades, ordinary.blades);
        }
        // Only the blue sets the flag.
        for ground in [
            Ground::Grass,
            Ground::Sand,
            Ground::SandAfterDark,
            Ground::Snow,
            Ground::SnowAfterDark,
            Ground::Autumn,
            Ground::Dim,
        ] {
            assert!(!ground.rimmed(), "{ground:?}");
        }
    }

    #[test]
    fn a_flagged_tile_takes_a_highlight_color_and_draws_no_blades() {
        let plain = lot(52, 100);
        let cam = camera(crate::Zoom::Near);
        let ordinary = Grass::new(&plain, &cam);
        let mut flags = TerrainFlags::new();
        flags.set([10, 10], 1);
        flags.set([11, 10], 2);
        flags.set([12, 10], 3);
        flags.set([13, 10], 4 | 0x80);
        flags.set([0, 10], 1);
        flags.set([64, 10], 1);
        assert_eq!(flags.get([12, 10]), 3);
        assert_eq!(flags.get([64, 10]), 0);
        let grass = Grass::with_flags(&plain, &cam, TerrainDetail::High, &flags);
        for (view, forced, color, blades) in [
            ([10, 10], 1, 0, false),
            ([11, 10], 2, 1, false),
            ([12, 10], 1, 0, false),
            ([13, 10], 0, 28, true),
            // Off the inner tiles the preparation never runs, and no blade
            // grows there anyway.
            ([0, 10], 0, 28, false),
        ] {
            assert_eq!(grass.forced(view), forced, "{view:?}");
            assert_eq!(flat_color(&grass, view), Some(color), "{view:?}");
            let highlighted =
                std::ptr::eq(grass.palette(view), highlight_palette_of(Ground::Grass));
            assert_eq!(highlighted, forced != 0, "{view:?}");
            assert!(std::ptr::eq(
                grass.packed_palette(view),
                packed(Ground::Grass, forced != 0)
            ));
            assert_eq!(grass.tile_blade_info(view, 3).is_some(), blades, "{view:?}");
        }
        // A flagged tile keeps its own shades and its blade count, which
        // the tiles after it carry on from.
        assert_eq!(grass.shades, ordinary.shades);
        assert_eq!(grass.blades, ordinary.blades);
        let column = columns(0, 100, [0; 4], [10; 4], [0; 4], 3)[0];
        assert!(grass.blades([10, 10], &column, 0).is_empty());
        assert!(!grass.blades([13, 10], &column, 0).is_empty());
    }

    #[test]
    fn a_flag_outranks_the_blue_rim() {
        let mut blue = lot(52, 100);
        blue.house = 99;
        let cam = camera(crate::Zoom::Far);
        let mut flags = TerrainFlags::new();
        flags.set([1, 10], 2);
        let grass = Grass::with_flags(&blue, &cam, TerrainDetail::High, &flags);
        assert_eq!(flat_color(&grass, [1, 10]), Some(1));
        assert_eq!(flat_color(&grass, [1, 11]), Some(0));
    }

    #[test]
    fn the_highlight_palettes_run_between_the_presets_tool_colors() {
        let first = |ground: Ground| highlight_palette_of(ground)[0];
        let second = |ground: Ground| highlight_palette_of(ground)[1];
        assert_eq!(first(Ground::Grass)[0][0], rgb565(0x14d525));
        assert_eq!(second(Ground::Grass)[0][0], rgb565(0xfe242e));
        assert_eq!(
            first(Ground::Grass)[127][0],
            rgb565(blend(0x14d525, 0x001400, 127.0 / 128.0))
        );
        // Every higher color repeats the second.
        assert!(
            highlight_palette_of(Ground::Grass)[2..]
                .iter()
                .all(|row| *row == second(Ground::Grass))
        );
        // The blue's first highlight is white through every shade, the
        // snow's black; the dim green has its own pair.
        let white = rgb565(0xffffff);
        assert!(first(Ground::Blue).iter().flatten().all(|&p| p == white));
        assert!(first(Ground::Snow).iter().flatten().all(|&p| p == 0));
        assert_eq!(first(Ground::Dim)[0][0], rgb565(0x5a645a));
        assert_eq!(second(Ground::Dim)[0][0], rgb565(0x2e3030));
        assert_eq!(first(Ground::Autumn)[0][0], rgb565(0xb47832));
        // The packed copy follows.
        assert_eq!(
            packed(Ground::Grass, true)[1][5][3],
            crate::canvas::pack_rgb(widen(second(Ground::Grass)[5][3]))
        );
    }

    #[test]
    fn no_flags_leave_the_ordinary_grass_as_it_was() {
        let plain = lot(52, 100);
        for detail in [
            TerrainDetail::High,
            TerrainDetail::Medium,
            TerrainDetail::Low,
        ] {
            let cam = camera(crate::Zoom::Medium);
            let a = Grass::with_detail(&plain, &cam, detail);
            let b = Grass::with_flags(&plain, &cam, detail, &TerrainFlags::new());
            assert_eq!(a.colors, b.colors);
            assert_eq!(a.shades, b.shades);
            assert_eq!(a.blades, b.blades);
            assert!(a.forced.is_empty() && b.forced.is_empty());
            for x in 0..ARRAY_SIZE {
                for y in 0..ARRAY_SIZE {
                    assert!(std::ptr::eq(a.palette([x, y]), palette_of(Ground::Grass)));
                    assert!(std::ptr::eq(
                        a.packed_palette([x, y]),
                        packed_palette(Ground::Grass)
                    ));
                }
            }
        }
    }

    #[test]
    fn band_culled_blades_match_unbanded_blades_in_exact_rank_order() {
        for (zoom_enum, zoom_lvl) in [
            (crate::Zoom::Far, 1),
            (crate::Zoom::Medium, 2),
            (crate::Zoom::Near, 3),
        ] {
            for grass_val in [-100i8, 0, 100] {
                let grass = Grass::new(&lot(64, grass_val), &camera(zoom_enum));
                let view = [10, 10];
                let cols = columns(0, 100, [0; 4], [10; 4], [20; 4], zoom_lvl);
                let info = grass.tile_blade_info(view, zoom_lvl).expect("has blades");
                let palette = packed_palette(grass.ground);
                let clip_bottom = 112;
                for (index, col) in cols.iter().enumerate() {
                    for &(by0, by1) in &[(0, 200), (95, 103), (103, 109), (109, 120), (120, 140)] {
                        let expected: Vec<_> = grass
                            .blades(view, col, index)
                            .into_iter()
                            .filter_map(|(bx, foot, h, rgb565)| {
                                let top = foot.saturating_sub(h - 1).max(0);
                                let bottom = foot.min(clip_bottom - 1);
                                (bottom >= by0 && top < by1).then_some((
                                    bx,
                                    top,
                                    bottom,
                                    crate::canvas::pack_rgb(widen(rgb565)),
                                ))
                            })
                            .collect();
                        let mut got = Vec::new();
                        grass.for_each_blade_in_band(
                            info,
                            palette,
                            col,
                            index,
                            clip_bottom,
                            by0,
                            by1,
                            |bx, top, bottom, packed| got.push((bx, top, bottom, packed)),
                        );
                        assert_eq!(
                            got, expected,
                            "zoom={zoom_lvl} grass={grass_val} col={index} band=[{by0},{by1})"
                        );
                    }
                }
            }
        }
    }
}
