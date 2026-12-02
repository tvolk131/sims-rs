//! Color math through the original's 16-bit display mode: 5-6-5 quantizing,
//! tints, the alpha blend table and clipping.

use super::*;

/// One color through the original's 16-bit display mode.
pub fn quantize565([r, g, b]: [u8; 3]) -> [u8; 3] {
    let (r, g, b) = (r >> 3, g >> 2, b >> 3);
    [
        (r << 3) | (r >> 2),
        (g << 2) | (g >> 4),
        (b << 3) | (b >> 2),
    ]
}

/// Red-tinted blocked-placement palette transform (`0x42242f` → `0x4b44eb(1)`
/// → `0x4c76d1` → `0x4b9425(3, 0.9)` → `0x49bd78`): converts `rgb` to a
/// 0.9× grayscale luminance `gray`, boosts the red channel by `+0x30`, and
/// packs the result through the display's 16-bit RGB565 palette (`0x4b9425`).
pub fn tint_blocked([r, g, b]: [u8; 3]) -> [u8; 3] {
    let sum = f32::from(r) + f32::from(g) + f32::from(b);
    let gray = ((sum * (1.0_f32 / 3.0) * 0.9_f32 + 0.5_f32).trunc() as i32).clamp(0, 255);
    let red = (gray + 0x30).clamp(0, 255);
    quantize565([red as u8, gray as u8, gray as u8])
}

/// The pointer palette's color (`+0x620`): `0x4b9299` builds it from the
/// sprite palette with `0x4b9395(1, 1.0, [0x6f0168] = 0.09)`, which puts
/// each entry through `0x49bbfe(rgb, 1.0, 0.09)` and then into the
/// display's 16-bit format. `0x49bbfe` lifts the luma of a YUV-like split
/// by 0.09 (about 23 of 255 on each channel), keeping the chroma:
///
/// - `R = r/255` and `G = g/255` are stored as `f32`; `B = b/255` stays on
///   the x87 stack (`0x49bc47`).
/// - `Y = (.587G + .299R) + .114B` and `U = .434B - (.146R + .288G)` are
///   stored as `f32`; `V = (.617R - .517G) - .1B` stays on the stack.
/// - `Y' = Y·1.0 + 0.09` (`f32` operands), then
///   `R' = (Y' - .001U) + 1.136V`, `G' = (Y' - .396U) - .578V` and
///   `B' = (2.041U + Y') - .002V`, each stored `f32`, clamped to `0..=1`
///   and taken as `(c·255 + 0.5)` truncated.
///
/// The level's light plays no part: the blitter picks this palette
/// instead of the lit one (`0x4c7740..0x4c779c`, `0x4c8262..0x4c82c4`).
pub fn tint_pointed(rgb: [u8; 3]) -> [u8; 3] {
    quantize565(lift_luma(rgb, 1.0, f32::from_bits(0x3db8_51ec)))
}

/// The original's 32 × 32 × 32 5-bit alpha-blend table (`0x6e5eac`),
/// precomputed in `sims-formats` to match `0x49a315..0x49a41c`.
#[inline]
pub(crate) fn blend_table() -> &'static [u8; 32 * 32 * 32] {
    sims_formats::blend_table::blend_table()
}

/// Clips a `[at, at + size)` span in `i64` to `[0, limit)`.
#[inline]
pub(crate) fn clip_span(at: i32, size: usize, limit: usize) -> (usize, usize, i64) {
    let wide = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    let (at, limit) = (i64::from(at), wide(limit));
    let low = at.clamp(0, limit);
    let high = at.saturating_add(wide(size)).clamp(low, limit);
    (low as usize, high as usize, at)
}

/// Clips a horizontal image span `[at, at + size)` to `[0, limit)` and
/// optional screen column bounds `[from, to)`, matching `scene::within`
/// without allocating a cropped image. Returns
/// `(x0, x1, ax, left_skip, rect_x, rect_w)`.
#[inline]
pub(crate) fn clip_x(
    at: i32,
    size: usize,
    limit: usize,
    columns: Option<[i32; 2]>,
) -> Option<(usize, usize, i64, usize, i32, usize)> {
    match columns {
        None => {
            let (x0, x1, ax) = clip_span(at, size, limit);
            Some((x0, x1, ax, 0, at, size))
        }
        Some([from, to]) => {
            let width = i64::try_from(size).ok()?;
            let left = (i64::from(from) - i64::from(at)).clamp(0, width);
            let right = (i64::from(to) - i64::from(at)).clamp(left, width);
            if left == right {
                return None;
            }
            let left_usize = usize::try_from(left).ok()?;
            let w = usize::try_from(right - left).ok()?;
            let shifted = at.saturating_add(i32::try_from(left).ok()?);
            let (x0, x1, ax) = clip_span(shifted, w, limit);
            Some((x0, x1, ax, left_usize, shifted, w))
        }
    }
}

#[inline]
fn blend565_with(table: &[u8; 32 * 32 * 32], src: [u8; 3], dst: [u8; 3], a: u8) -> [u8; 3] {
    let row = usize::from(a >> 3) << 10;
    let look = |s: u8, d: u8| table[row | (usize::from(s >> 3) << 5) | usize::from(d >> 3)];
    let r5 = look(src[0], dst[0]);
    let g5 = look(src[1], dst[1]);
    let b5 = look(src[2], dst[2]);
    let g6 = g5 << 1;
    [
        (r5 << 3) | (r5 >> 2),
        (g6 << 2) | (g6 >> 4),
        (b5 << 3) | (b5 >> 2),
    ]
}

#[inline(always)]
pub(crate) fn blend565_packed(
    table: &[u8; 32 * 32 * 32],
    src: [u8; 3],
    dst_packed: u32,
    a: u8,
) -> u32 {
    let row = usize::from(a >> 3) << 10;
    let dr = ((dst_packed >> 19) & 31) as usize;
    let dg = ((dst_packed >> 11) & 31) as usize;
    let db = ((dst_packed >> 3) & 31) as usize;
    let r5 = table[row | (usize::from(src[0] >> 3) << 5) | dr];
    let g5 = table[row | (usize::from(src[1] >> 3) << 5) | dg];
    let b5 = table[row | (usize::from(src[2] >> 3) << 5) | db];
    let g6 = g5 << 1;
    pack_rgb([
        (r5 << 3) | (r5 >> 2),
        (g6 << 2) | (g6 >> 4),
        (b5 << 3) | (b5 >> 2),
    ])
}

/// Blends `src` over `dst` at 8-bit alpha `a` as the original's 16-bit
/// 5-6-5 blitters do (`0x4bbab8` at `0x4bbc04..0x4bbc7d`, `0x4bc2eb`,
/// `0x49a60b`): each channel takes its top 5 bits (green drops its lowest
/// 6th bit: `g6 >> 1`), looks up `0x6e5eac[a >> 3][src5][dst5]`, and packs
/// `(r5, g5 << 1, b5)` back into 5-6-5 (green's low bit is always 0),
/// widened to 8 bits a channel.
///
/// For every SPR2 5-bit alpha `k` in `0..=31`, `((k * 255) / 31) >> 3 == k`,
/// so `a >> 3` recovers the original's exact 5-bit alpha.
pub fn blend565(src: [u8; 3], dst: [u8; 3], a: u8) -> [u8; 3] {
    blend565_with(blend_table(), src, dst, a)
}
