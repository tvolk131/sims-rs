//! An image with a depth buffer, and the one way sprites are drawn into it.
//!
//! Depth follows the original's sense: a smaller value is closer to the
//! camera, and a pixel that ties with what is there replaces it, so a later
//! draw wins (the `<=` test of the old prototype's reading of the sprite
//! blitters, `legacy-final:crates/sims-sim/src/lot_presenter/sprite2_clipped.rs`).
//!
//! Depth is the original's 16-bit depth (see [`crate::depth`]): what a
//! pixel stores is held to 0 to 65535, where the original keeps the low
//! 16 bits; the two differ only off the original's tables.
//!
//! # Which object drew a pixel
//!
//! The canvas also keeps, for each pixel, the ID of the object or person
//! that drew it last, for finding what a click hit:
//! [`Canvas::id_at`]. Whatever draws sets the pen first with
//! [`Canvas::set_id`]; every pixel the canvas takes after that (one that
//! passes the depth test and is not fainter than [`FAINT`], blended or
//! not) takes the pen's ID with it. [`crate::draw`] gives each object
//! sprite its object ID (the key in `World::objects`) and terrain, floors,
//! walls and trims none; `sims_people::People::draw_on_lot` gives each
//! person's pixels the person's object ID. So after the lot and its people
//! are drawn, `id_at` names the object or person shown at a pixel, and a
//! person or object hidden behind a wall is named nowhere. Each tile of a
//! multi-tile object is its own object and names itself.

pub use crate::depth::EMPTY;
use crate::depth::{Anchor, Depth};
use crate::light::{self, Light};
use wide::{CmpGt, CmpLt, i32x4, u16x8, u32x4};

mod band;
mod band_sprites;
mod blend;
mod draw;
mod ids;
mod image;
mod surface;
#[cfg(test)]
mod tests;

pub(crate) use blend::{blend_table, blend565_packed, clip_span, clip_x};
pub use blend::{blend565, quantize565, tint_blocked, tint_pointed};

/// Row-hoisted wall depth strategy for [`CanvasBand::draw_wall_masked_flat`]
/// and [`CanvasBand::draw_wall_masked_shaded`].
#[derive(Debug, Clone, Copy)]
pub(crate) enum WallDepth {
    Straight {
        anchor: Anchor,
        first: i32,
        sprite_left: i32,
    },
    Diagonal {
        anchor: Anchor,
        edge_on: bool,
    },
}

/// Depth strategy for [`CanvasBand::blit_depth_sprite_flat`].
#[derive(Debug, Clone, Copy)]
pub(crate) enum SpriteDepth {
    Flat(i32),
    Sprite(Anchor),
    Trim { anchor: Anchor, left: i32 },
}

/// Packs an RGBA pixel `[r, g, b, a]` into `0x00RRGGBB` (`pack_rgb([r, g, b])`).
#[inline]
const fn pack_rgba_le(px: [u8; 4]) -> u32 {
    u32::from_le_bytes(px).swap_bytes() >> 8
}

/// The faintest alpha drawn: 8 of the files' 31 steps (8 * 255 / 31,
/// rounded down). The original's SPR2 object blitters (`0x4bbab8` at
/// `0x4bbbe4`, `0x4bc080` at `0x4bc13f`, and their clipped/flipped
/// variants) skip pixels whose 5-bit alpha is `<= 7`, leaving both colour
/// and depth untouched.
pub const FAINT: u8 = 65;

/// Empty 16-bit depth stored in [`Canvas::depth`] (`65535`, matching [`EMPTY`]).
pub const EMPTY_DEPTH: u16 = u16::MAX;

/// Sentinel stored in [`Canvas::ids`] when no object or person drew a pixel.
/// Object IDs (`0`..`< 65535`) and neighborhood lot IDs (`< 100`) never equal
/// `u16::MAX`.
pub const ID_NONE: u16 = u16::MAX;

/// Packs 8-bit `[r, g, b]` into `0x00RRGGBB` (matching `softbuffer` directly).
#[inline(always)]
pub const fn pack_rgb([r, g, b]: [u8; 3]) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

/// Unpacks `0x00RRGGBB` back into 8-bit `[r, g, b]`.
#[inline(always)]
pub const fn unpack_rgb(pixel: u32) -> [u8; 3] {
    [(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8]
}

/// Clamps an `i32` depth into the canvas's 16-bit `0..=65535` range.
#[inline(always)]
pub const fn clamp_depth(d: i32) -> u16 {
    if d <= 0 {
        0
    } else if d >= EMPTY {
        EMPTY_DEPTH
    } else {
        d as u16
    }
}

#[inline(always)]
pub(crate) fn encode_id(id: Option<u16>) -> u16 {
    match id {
        Some(v) => {
            assert_ne!(v, ID_NONE, "Canvas pick ID u16::MAX is reserved as ID_NONE");
            v
        }
        None => ID_NONE,
    }
}

#[inline(always)]
pub(crate) const fn decode_id(raw: u16) -> Option<u16> {
    if raw == ID_NONE { None } else { Some(raw) }
}

/// A contiguous horizontal span of active (non-transparent) columns in one
/// sprite row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RowSpan {
    /// Inclusive start column in `0..width`.
    pub start: u32,
    /// Exclusive end column in `start..=width`.
    pub end: u32,
    /// True iff every pixel in `start..end` meets the opaque alpha threshold.
    pub all_opaque: bool,
}

/// Precompiled active column spans per row for a decoded [`Image`], allowing
/// blitters to skip transparent margins and interior cutouts (50–80% of
/// isometric floor diamonds, wall masks, and furniture bounding boxes) and
/// specialize opaque runs without per-pixel alpha checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowSpans {
    pub width: usize,
    pub height: usize,
    runs: Vec<RowSpan>,
    row_offsets: Vec<u32>,
}

/// Disjoint horizontal row band of a [`Canvas`], enabling 100% safe parallel
/// multi-threaded band rasterization (`std::thread::scope` + `chunks_mut`).
pub(crate) struct CanvasBand<'a> {
    pub width: usize,
    pub height: usize,
    pub y0: usize,
    pub y1: usize,
    /// Column window `[x_lo, x_hi)` (within `0..=width`): blitters draw only
    /// these columns of the band's rows (`0..width` for a whole-row band).
    pub x_lo: usize,
    pub x_hi: usize,
    pub color: &'a mut [u32],
    pub depth: &'a mut [u16],
    pub ids: &'a mut [u16],
    pub censor_depth: Option<&'a mut [u16]>,
}

/// A decoded sprite frame: straight-alpha RGBA and, if it has one, a depth
/// byte per pixel (255 where nothing is drawn).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    pub depth: Option<Vec<u8>>,
}

/// An RGB image with a depth per pixel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    /// Packed `0x00RRGGBB` pixels (matching `softbuffer` directly, 4-byte aligned).
    pub color: Vec<u32>,
    /// 16-bit depth per pixel (`0..=65535`, [`EMPTY_DEPTH`] = empty).
    pub depth: Vec<u16>,
    /// For each pixel, the ID of what drew it last ([`Canvas::id_at`]), with
    /// [`ID_NONE`] (`u16::MAX`) denoting none.
    ids: Vec<u16>,
    /// Optional per-pixel depth-write mask (`1` where a depth-writing sprite
    /// pass wrote `depth`, `None` on normal frames for zero overhead).
    /// Optional shadow depth buffer seeded from static `lot_depth` while
    /// tracking depth-writing moving 2D sprites for full-view censoring
    /// (`0x4a94ab` -> `0x4aa1d7` -> `0x4a8e6c` -> `0x4ac301`). Updated only
    /// when a moving 2D sprite or SPR2 headline actually wins the main depth
    /// test (`d <= canvas.depth[i] + slack`), so visible 3D Sim pixels in
    /// front of a sprite (`mesh < sprite <= censor_plane`) remain at
    /// `lot_depth` and are always mosaicked.
    censor_depth: Option<Vec<u16>>,
    /// The ID the pixels drawn now take ([`Canvas::set_id`]), or [`ID_NONE`].
    pen: u16,
    /// For each ID, the screen rectangle its images were drawn into since
    /// the canvas was cleared ([`Canvas::drawn`]).
    rects: std::collections::BTreeMap<u16, Rect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IdRect {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    offset: usize,
}

/// Which object or person drew each pixel of a canvas, kept apart from
/// it: what [`Canvas::id_at`] read when it was taken ([`Canvas::ids`],
/// [`Ids::take`], [`Ids::take_rects`]). A frame drawn in passes keeps the IDs
/// of a pass this way before the next draws over them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ids {
    rects: Vec<IdRect>,
    pool: Vec<u16>,
}

/// A screen rectangle: left, top, right and bottom, the right and bottom
/// edges outside it.
pub type Rect = [i32; 4];

/// `0x49bbfe(rgb, scale, offset)` on 8-bit color, before the display's
/// format (see [`tint_pointed`]). The x87's 80-bit values that are not
/// stored are kept as `f64`.
pub(crate) fn lift_luma([r, g, b]: [u8; 3], scale: f32, offset: f32) -> [u8; 3] {
    let k = f32::from_bits(0x3b80_8081); // [0x667664] = 1/255
    let red = f64::from(f32::from(r) * k);
    let green = f64::from(f32::from(g) * k);
    let blue = f64::from(k) * f64::from(b);
    let y = f64::from((green * 0.587 + red * 0.299 + blue * 0.114) as f32);
    let u = f64::from((blue * 0.434 - (red * 0.146 + green * 0.288)) as f32);
    let v = red * 0.617 - green * 0.517 - blue * 0.1;
    let lifted = y * f64::from(scale) + f64::from(offset);
    let channel = |c: f64| {
        let c = f64::from(c as f32).clamp(0.0, 1.0);
        (c * 255.0 + 0.5) as u8
    };
    [
        channel(lifted - u * 0.001 + v * 1.136),
        channel(lifted - u * 0.396 - v * 0.578),
        channel(u * 2.041 + lifted - v * 0.002),
    ]
}
