//! The last stage of the full-body still of a Sim, as Complete Collection
//! 1.91 `Sims.exe` finishes it in `0x592e07`: the figure is moved to the
//! middle of the picture and the picture is halved to `100×220`.
//!
//! The still is the picture the family web export draws for each Sim. The
//! export's two page writers `0x4dcaf0` and `0x4dde45` (`0x4e2e4c` picks
//! one by the family's house field `+0x110`) both call `0x4dc8ce`
//! (`0x4dd11d`, `0x4de420`), which calls `0x4eae51` (`0x4dcab9`); that
//! calls `0x4e80af`, the only caller of `0x592e07` (`0x4e80f5`), and the
//! widget takes the picture at `0x5a5f79`. It is not the live
//! Create-a-Family preview, which draws straight at `100×220`
//! ([`crate::caf_preview::render_turntable`]).
//!
//! `0x592e07` renders the posed Sim into the `(0, 0, 200, 440)` rectangle
//! of the 3D device's surface (`[[0x6e48bc]+0x3c]`, `0x592ea3`), cleared to
//! a background colour the caller passes (`0xffffff` from the export,
//! made a pixel word at `0x4eae9e`). The `200×440` surface it allocates
//! (`0x592e34`..`0x592e83`) only keeps what that rectangle held before.
//! Every later step stays inside the rectangle ([`FULL_BODY_CANVAS`]).
//! This module takes the rectangle's pixels and does what `0x592e07` does
//! after the render (`0x5934f3`..`0x593775`):
//!
//! 1. [`recentre_full_body`]: the figure's bounding box is found
//!    (`0x4c357c`), cut out, the rectangle cleared, and the box put back
//!    centred across and standing [`FULL_BODY_FOOT_MARGIN`] pixels above
//!    the bottom edge.
//! 2. The rectangle is widened or heightened to the `100:220` aspect
//!    (`0x593678`..`0x593747`). It is the whole `200×440`, whose aspect
//!    already rounds to the target, so this never moves an edge; it is
//!    ported to show that.
//! 3. The rectangle is resized by `100 / width` across and `220 / height`
//!    down (`0x593747`..`0x593775`) with the two-pass cubic filter
//!    `0x4ba79c` ([`crate::caf_preview::hermite_resample`]).
//!
//! Two things are assumed, not shown. The device surface is 5-6-5:
//! `0x4ba79c` packs 5-6-5 when the device's format `[[0x6e48bc]+0x34]` is
//! 2 and 5-5-5 when it is 1 (`0x4bb479`, `0x4bb448`), and `0x4c357c`'s
//! background compare depends on it too. And the surface has no colour
//! key: `0x4ba79c` keys on the source surface's own flag (bit 2 of `+0x28`,
//! key at `+0x24`, `0x4ba84c`..`0x4ba85f`). Its fifth argument, 0 here,
//! only says not to build an alpha surface (`0x4ba99a`).
//!
//! The render itself (camera, pose and lights, `0x592e07`..`0x5934ee`) is
//! not ported, and nothing in the port draws the web export's pictures.

use crate::caf_preview::{hermite_resample, pack_rgb565, unpack_rgb565};
use crate::raster::Canvas;

/// The rectangle `0x592e07` renders the still into: `0xc8 × 0x1b8`
/// (`0x592e20`).
pub const FULL_BODY_CANVAS: [u32; 2] = [200, 440];

/// The finished still's size: the surface's rectangle resized by
/// `[0x66674c] / width` (100) across and `[0x672054] / height` (220) down.
pub const FULL_BODY_SIZE: [u32; 2] = [100, 220];

/// How far above the surface's bottom edge [`recentre_full_body`] stands
/// the figure (`0x593638`, `0x59363d`: `0x28` off both the box's top and
/// bottom edges).
pub const FULL_BODY_FOOT_MARGIN: u32 = 40;

/// The aspect `0x593678` fits the rectangle to, width over height:
/// `[0x67205c]`, `100 / 220` as a single-precision float.
const ASPECT: f32 = 0.454_545_47;

/// Its inverse, `[0x672058]`: the height a wide rectangle is grown to is
/// its width times this.
const INVERSE_ASPECT: f32 = 2.2;

/// The box of the pixels of `surface` whose 5-6-5 word is not `background`,
/// as `[left, top, right, bottom]` with the right and bottom edges
/// exclusive, or `None` when every pixel is the background.
///
/// `0x4c357c` counts the background rows at the top (`0x4c362e`) and, when
/// some row is not all background, at the bottom; then, over the rows
/// between, the fewest background pixels any row starts with and ends with
/// (`0x4c3738`). It succeeds only when the left and right counts leave a
/// column and the top and bottom ones a row (`0x4c3601`..`0x4c3620`): an
/// all-background surface fails, and any other gets its tight box.
fn covered_bounds(surface: &Canvas, background: u16) -> Option<[u32; 4]> {
    let covered = |x: u32, y: u32| {
        let p = ((y * surface.width + x) * 4) as usize;
        let rgb = [surface.rgba[p], surface.rgba[p + 1], surface.rgba[p + 2]];
        pack_rgb565(rgb) != background
    };
    let mut bounds: Option<[u32; 4]> = None;
    for y in 0..surface.height {
        for x in 0..surface.width {
            if covered(x, y) {
                let b = bounds.get_or_insert([x, y, x + 1, y + 1]);
                b[0] = b[0].min(x);
                b[1] = b[1].min(y);
                b[2] = b[2].max(x + 1);
                b[3] = b[3].max(y + 1);
            }
        }
    }
    bounds
}

/// Moves the figure in `surface` to where `0x592e07` stands it
/// (`0x5934f3`..`0x593670`), and returns whether it moved anything.
///
/// The figure is every pixel whose 5-6-5 word is not `background`. Its
/// bounding box (`covered_bounds`, `0x4c357c`) is copied out, the whole
/// surface cleared to `background` (`0x5935ed`), and the box copied back
/// with its left edge at half the spare width, cut toward zero, and its
/// bottom edge [`FULL_BODY_FOOT_MARGIN`] pixels above the surface's
/// (`0x5935fc`..`0x593660`). An all-background surface is left as it is.
///
/// A box taller than the surface less the margin would start above the
/// top edge. The rows that would land above it are dropped here. 1.91
/// blits into the device surface, where they would fall outside the
/// rectangle; how its blit (`vtable+0x9c`) clips them is not checked.
pub fn recentre_full_body(surface: &mut Canvas, background: u16) -> bool {
    let Some([left, top, right, bottom]) = covered_bounds(surface, background) else {
        return false;
    };
    let (box_w, box_h) = (right - left, bottom - top);
    let mut figure = Vec::with_capacity((box_w * box_h * 4) as usize);
    for y in top..bottom {
        let row = ((y * surface.width + left) * 4) as usize;
        figure.extend_from_slice(&surface.rgba[row..row + (box_w * 4) as usize]);
    }

    let [r, g, b] = unpack_rgb565(background);
    for pixel in surface.rgba.as_chunks_mut::<4>().0 {
        *pixel = [r, g, b, 255];
    }

    let dst_left = (surface.width - box_w) / 2;
    let dst_top = i64::from(surface.height) - i64::from(box_h) - i64::from(FULL_BODY_FOOT_MARGIN);
    for (sy, line) in figure.chunks_exact((box_w * 4) as usize).enumerate() {
        let Ok(y) = u32::try_from(dst_top + sy as i64) else {
            continue;
        };
        let row = ((y * surface.width + dst_left) * 4) as usize;
        surface.rgba[row..row + line.len()].copy_from_slice(line);
    }
    true
}

/// `rect` (`[left, top, right, bottom]`) grown to the `100:220` aspect as
/// `0x593678`..`0x593747` grows it.
///
/// The width over the height is compared with [`ASPECT`]. Wider, the
/// target height is the width times [`INVERSE_ASPECT`] plus a half, cut
/// toward zero (`0x636128`) and capped at 440; narrower, the target width
/// is the height times [`ASPECT`] plus a half, capped at 200. The
/// shortfall is split between the two edges, the odd pixel going to the
/// bottom or right edge; a target no longer than the side changes nothing.
///
/// The ratio is divided at the x87's 53-bit precision here. At the 24-bit
/// precision Direct3D may leave set, `200 / 440` rounds to [`ASPECT`] and
/// neither branch runs; at 53 bits it is just under, and the narrow
/// branch's target is exactly 200. The whole rectangle is unchanged either
/// way.
fn fit_full_body_rect(rect: [i32; 4]) -> [i32; 4] {
    let [mut left, mut top, mut right, mut bottom] = rect;
    let width = right - left;
    let height = bottom - top;
    let ratio = f64::from(width as f32) / f64::from(height);
    let grow = |target: f64, cap: i32, side: i32| (target as i32).min(cap) - side;
    if ratio > f64::from(ASPECT) {
        let target = f64::from(width as f32) * f64::from(INVERSE_ASPECT) + 0.5;
        let extra = grow(target, FULL_BODY_CANVAS[1] as i32, height);
        if extra >= 1 {
            top -= extra / 2;
            bottom += extra - extra / 2;
        }
    } else if ratio < f64::from(ASPECT) {
        let target = f64::from(height) * f64::from(ASPECT) + 0.5;
        let extra = grow(target, FULL_BODY_CANVAS[0] as i32, width);
        if extra >= 1 {
            left -= extra / 2;
            right += extra - extra / 2;
        }
    }
    [left, top, right, bottom]
}

/// The finished full-body still: `surface`, the `200×440` picture
/// `0x592e07` renders over `background` (a 5-6-5 word), with the figure
/// moved ([`recentre_full_body`]) and the picture resized to
/// [`FULL_BODY_SIZE`] (`0x593678`..`0x593775`).
///
/// The resize runs over the fitted rectangle (`fit_full_body_rect`,
/// the whole surface) at `100 / width` across and `220 / height` down,
/// both a half; `0x4ba79c` makes each side the ceiling of the source's
/// times its scale (`0x4ba896`..`0x4ba8fa`) and filters in 5-6-5. The
/// result is opaque.
///
/// Returns an error if `surface` is not [`FULL_BODY_CANVAS`] in size.
pub fn finish_full_body(surface: &Canvas, background: u16) -> Result<Canvas, String> {
    let [width, height] = FULL_BODY_CANVAS;
    if [surface.width, surface.height] != FULL_BODY_CANVAS {
        return Err(format!(
            "full-body surface is {}x{}, not {width}x{height}",
            surface.width, surface.height
        ));
    }
    let mut picture = surface.clone();
    recentre_full_body(&mut picture, background);

    let fitted = fit_full_body_rect([0, 0, width as i32, height as i32]);
    let crop = fitted.map(|edge| u32::try_from(edge).unwrap_or(0));
    let (crop_w, crop_h) = (crop[2] - crop[0], crop[3] - crop[1]);
    let x_scale = FULL_BODY_SIZE[0] as f32 / crop_w as f32;
    let y_scale = FULL_BODY_SIZE[1] as f32 / crop_h as f32;
    let side = |len: u32, scale: f32| (f64::from(len as f32) * f64::from(scale)).ceil() as u32;
    hermite_resample(
        &picture,
        crop,
        [side(crop_w, x_scale), side(crop_h, y_scale)],
        true,
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACKGROUND: u16 = 0x001f;
    const FIGURE: [u8; 4] = [0xf8, 0x00, 0x00, 255];

    fn surface_with_box(left: u32, top: u32, width: u32, height: u32) -> Canvas {
        let [w, h] = FULL_BODY_CANVAS;
        let [r, g, b] = unpack_rgb565(BACKGROUND);
        let mut surface = Canvas::new(w, h, [r, g, b, 255]);
        for y in top..top + height {
            for x in left..left + width {
                let p = ((y * w + x) * 4) as usize;
                surface.rgba[p..p + 4].copy_from_slice(&FIGURE);
            }
        }
        surface
    }

    fn figure_box(surface: &Canvas) -> Option<[u32; 4]> {
        covered_bounds(surface, BACKGROUND)
    }

    #[test]
    fn the_figure_is_centred_across_and_stands_40_pixels_above_the_bottom() {
        let mut surface = surface_with_box(5, 7, 10, 20);
        assert!(recentre_full_body(&mut surface, BACKGROUND));
        // (200 - 10) / 2 = 95 across; 440 - 20 - 40 = 380 down.
        assert_eq!(figure_box(&surface), Some([95, 380, 105, 400]));
        assert_eq!(surface, surface_with_box(95, 380, 10, 20));

        // An odd spare width rounds the left edge down: (200 - 11) / 2 = 94.
        let mut surface = surface_with_box(150, 0, 11, 3);
        assert!(recentre_full_body(&mut surface, BACKGROUND));
        assert_eq!(figure_box(&surface), Some([94, 397, 105, 400]));
    }

    #[test]
    fn the_whole_box_moves_with_its_background_pixels() {
        // Two pixels at opposite corners of a 6x4 box: the box keeps its
        // shape, background inside it included.
        let mut surface = surface_with_box(20, 30, 1, 1);
        let p = ((33 * 200 + 25) * 4) as usize;
        surface.rgba[p..p + 4].copy_from_slice(&FIGURE);
        assert!(recentre_full_body(&mut surface, BACKGROUND));
        let mut expected = surface_with_box(97, 396, 1, 1);
        let p = ((399 * 200 + 102) * 4) as usize;
        expected.rgba[p..p + 4].copy_from_slice(&FIGURE);
        assert_eq!(surface, expected);
    }

    #[test]
    fn a_surface_of_background_is_left_alone() {
        let blank = surface_with_box(0, 0, 0, 0);
        let mut surface = blank.clone();
        assert!(!recentre_full_body(&mut surface, BACKGROUND));
        assert_eq!(surface, blank);

        // The surface is 5-6-5: a colour that packs to the background's
        // word is the background.
        let mut surface = blank.clone();
        surface.rgba[0..4].copy_from_slice(&[3, 2, 255, 255]);
        let before = surface.clone();
        assert!(!recentre_full_body(&mut surface, BACKGROUND));
        assert_eq!(surface, before);
    }

    #[test]
    fn a_figure_taller_than_the_room_above_the_margin_loses_its_top_rows() {
        let mut surface = surface_with_box(0, 0, 30, 430);
        assert!(recentre_full_body(&mut surface, BACKGROUND));
        assert_eq!(figure_box(&surface), Some([85, 0, 115, 400]));
    }

    #[test]
    fn the_whole_surface_already_has_the_still_s_aspect() {
        assert_eq!(fit_full_body_rect([0, 0, 200, 440]), [0, 0, 200, 440]);
    }

    #[test]
    fn a_rectangle_off_the_aspect_grows_evenly_with_the_odd_pixel_last() {
        // Wide: 10 x 4 grows to 10 x 22 (10 * 2.2 + 0.5, cut), 9 rows above
        // and 9 below.
        assert_eq!(fit_full_body_rect([50, 100, 60, 104]), [50, 91, 60, 113]);
        // Narrow: 10 x 100 grows to 45 x 100 (100 * 0.45454547 + 0.5, cut),
        // 17 columns left and 18 right.
        assert_eq!(fit_full_body_rect([50, 0, 60, 100]), [33, 0, 78, 100]);
        // One short: the pixel goes to the bottom.
        assert_eq!(fit_full_body_rect([0, 0, 5, 10]), [0, 0, 5, 11]);
        // The targets are capped at the surface's sides: 300 * 2.2 + 0.5
        // = 660 rows down to 440, and 500 * 0.45454547 + 0.5 = 227
        // columns down to 200.
        assert_eq!(fit_full_body_rect([0, 0, 300, 100]), [0, -170, 300, 270]);
        assert_eq!(fit_full_body_rect([0, 0, 1, 500]), [-99, 0, 101, 500]);
    }

    #[test]
    fn the_still_is_the_recentred_surface_halved() {
        let surface = surface_with_box(3, 10, 40, 300);
        let still = finish_full_body(&surface, BACKGROUND).unwrap();
        assert_eq!([still.width, still.height], FULL_BODY_SIZE);

        let mut recentred = surface.clone();
        assert!(recentre_full_body(&mut recentred, BACKGROUND));
        let halved =
            hermite_resample(&recentred, [0, 0, 200, 440], FULL_BODY_SIZE, true, false).unwrap();
        assert_eq!(still, halved);

        // The figure lands centred and above the margin, at half scale.
        let at = |x: u32, y: u32| {
            let p = ((y * 100 + x) * 4) as usize;
            [still.rgba[p], still.rgba[p + 1], still.rgba[p + 2]]
        };
        let [r, g, b] = unpack_rgb565(BACKGROUND);
        assert_eq!(at(50, 150), [FIGURE[0], FIGURE[1], FIGURE[2]]);
        assert_eq!(at(50, 219), [r, g, b]);
        assert_eq!(at(5, 150), [r, g, b]);
    }

    #[test]
    fn a_plain_surface_halves_to_its_own_colour() {
        let surface = surface_with_box(0, 0, 0, 0);
        let still = finish_full_body(&surface, BACKGROUND).unwrap();
        let [r, g, b] = unpack_rgb565(BACKGROUND);
        assert!(
            still
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [r, g, b, 255])
        );
    }

    #[test]
    fn only_the_200_by_440_surface_is_finished() {
        let small = Canvas::new(100, 220, [0, 0, 0, 255]);
        assert!(finish_full_body(&small, BACKGROUND).is_err());
    }
}
