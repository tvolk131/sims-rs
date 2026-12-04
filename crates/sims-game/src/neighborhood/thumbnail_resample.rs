//! The lot's map thumbnail resized as 1.91 resizes a picture (0x4ba79c),
//! colour key included.
//!
//! 1.91 shrinks a house's picture with 0x4ba79c: `0x4b1ca6` → `0x4b2b1a`
//! renders the lot, then `0x4ba778` passes one scale (`[0x666a48]`, 0.25)
//! for both axes. The port renders its own picture at a size of its own and
//! fills the map cell exactly, so it passes one scale per axis, the cell's
//! side over the picture's, as the size-targeted wrapper `0x4ba713` does
//! (`0x4ba750..0x4ba76b`). `sims-render` ports the same resampler for the
//! object pictures (`assets/preview.rs`), without a key; its functions are
//! private to that crate, so the filter is repeated here with the key.
//!
//! The picture's background is the colour key (`0x4b3065..0x4b3075` keys
//! the surface when its background is the key), so the key is on
//! (surface `[+0x28] & 2`, `0x4ba84c..0x4ba85f`): a source pixel equal to
//! it adds nothing, not even weight (`0x4bad88..0x4bad91`,
//! `0x4bb1e6..0x4bb1ef`), and a pixel whose weight sums under
//! [`LEAST_WEIGHT`] takes the key (`0x4baeca..0x4baed9`,
//! `0x4bb322..0x4bb337`). The across pass writes the key into its
//! intermediate picture, so the down pass skips those pixels too.

use sims_render::neighborhood::{pack_565, unpack_565_top};

/// The scale below which 0x4ba79c does nothing (0x4ba7af, `[0x668830]`).
const LEAST_SCALE: f32 = 1e-6;
/// The least total weight a pixel needs to be drawn; below it the pixel
/// takes the colour key (0x4baeca, `[0x668820]`).
const LEAST_WEIGHT: f32 = 0.46875;

/// Source pixel `j` of a line `size` long, mirrored back in at either end
/// without repeating the edge (0x4babeb..0x4bac00). A 1-pixel line is
/// taken as its only pixel.
fn reflect(mut j: i64, size: i64) -> usize {
    if size <= 1 {
        return 0;
    }
    loop {
        if j < 0 {
            j = -j;
        } else if j >= size {
            j = 2 * size - j - 2;
        } else {
            return j as usize;
        }
    }
}

/// The sources of pixel `i` along an axis of `src` pixels at `scale`
/// (0x4baa3c..0x4bac5a, 0x4baf63..0x4bb0fb): the cubic
/// `(2t - 3)t^2 + 1` on `|t| < 1`, widened by `1 / scale` when shrinking.
/// Pixel `i` centres on `i / scale` as a single-precision float and takes
/// source pixels from the ceiling of `i / scale - width` to the floor of
/// its centre plus the width; the weights are divided by their sum
/// (multiplied by it when the sum is 1e-12 or less, 0x4bac23).
fn contribution(i: usize, src: usize, scale: f32) -> Vec<(usize, f32)> {
    let (width, factor) = if scale < 1.0 {
        let width = 1.0 / f64::from(scale);
        (width as f32, (1.0 / width) as f32)
    } else {
        (1.0, 1.0)
    };
    let exact = i as f64 / f64::from(scale);
    let centre = f64::from(exact as f32);
    let first = (exact - f64::from(width)).ceil() as i64;
    let last = (centre + f64::from(width)).floor() as i64;
    let mut sum = 0.0;
    let mut list: Vec<(usize, f32)> = (first..=last)
        .map(|j| {
            let t = ((centre - j as f64) * f64::from(factor)).abs();
            let filter = if t < 1.0 {
                (2.0 * t - 3.0) * t * t + 1.0
            } else {
                0.0
            };
            let weight = filter * f64::from(factor);
            sum += weight;
            (reflect(j, src as i64), weight as f32)
        })
        .collect();
    let k = if sum > 1e-12 { 1.0 / sum } else { sum };
    for (_, weight) in &mut list {
        *weight = (f64::from(*weight) * k) as f32;
    }
    list
}

/// How far apart 0x4ba79c lays out each output pixel's sources in its one
/// source buffer (0x4baa6a..0x4baa7b): twice the across filter's width
/// plus 1, cut toward zero. The down pass reuses it (0x4bafa6..0x4bafc4).
fn slot_spacing(x_scale: f32) -> usize {
    let width = if x_scale < 1.0 {
        (1.0 / f64::from(x_scale)) as f32
    } else {
        1.0
    };
    (2.0 * f64::from(width) + 1.0) as usize
}

/// Pixel `i`'s sources (of `dst` along the axis) as 0x4ba79c reads them
/// back from its one buffer, where each pixel's sources start at
/// `pixel * spacing` (0x4bab10). It builds and normalizes the pixels in
/// order, so a pixel with more sources than `spacing` spills into the next
/// pixel's slots, and the later pixels' sources then overwrite that tail;
/// pixel `i` still reads as many sources as it built, and [`filtered`]
/// divides by their weights' sum, no longer 1 once overwritten. The down
/// pass spills when its filter is wider than the across one by enough to
/// cross an integer. Built per pixel, from the later pixels that reach
/// back into its slots, so no axis-long table is kept.
fn shared_contribution(
    i: usize,
    dst: usize,
    src: usize,
    scale: f32,
    spacing: usize,
) -> Vec<(usize, f32)> {
    let mut own = contribution(i, src, scale);
    let (start, end) = (i * spacing, i * spacing + own.len());
    let mut j = i + 1;
    while j < dst && j * spacing < end {
        let later = contribution(j, src, scale);
        for (at, &entry) in (j * spacing..end).zip(&later) {
            own[at - start] = entry;
        }
        j += 1;
    }
    own
}

/// One pixel filtered from its sources (0x4bad4c..0x4baf18,
/// 0x4bb1a6..0x4bb379): a source equal to `key` is skipped; each channel
/// and the weight are summed as single-precision floats; under
/// [`LEAST_WEIGHT`] in all the pixel is `key`, else each channel is its sum
/// over the weight's, plus a half, cut toward zero, packed 5-6-5
/// (0x4bb479).
fn filtered(sources: &[(usize, f32)], key: u16, pixel: impl Fn(usize) -> u16) -> u16 {
    let mut sums = [0f32; 3];
    let mut total = 0f32;
    for &(n, weight) in sources {
        let word = pixel(n);
        if word == key {
            continue;
        }
        let weight64 = f64::from(weight);
        for (sum, channel) in sums.iter_mut().zip(unpack_565_top(word)) {
            *sum = (f64::from(*sum) + f64::from(channel) * weight64) as f32;
        }
        total = (f64::from(total) + weight64) as f32;
    }
    if total < LEAST_WEIGHT {
        return key;
    }
    let k = 1.0 / f64::from(total);
    pack_565(sums.map(|sum| (k * f64::from(sum) + 0.5) as i64 as u8))
}

/// The output side 0x4ba79c makes of `src` at `scale` (0x4ba896..0x4ba8fa):
/// the ceiling of the side times the scale, rounded to the nearest.
fn side(src: usize, scale: f32) -> usize {
    (src as f32 as f64 * f64::from(scale)).ceil() as usize
}

/// The `width`×`height` 5-6-5 `surface`, keyed by `key`, resized to fill
/// `cell` as the size-targeted wrapper 0x4ba713 → 0x4ba79c does: each
/// axis's requested scale is the cell's side over the surface's, the output
/// is [`side`] of each, and the filter's scales are then the output sides
/// over the surface's as single-precision floats (0x4ba8ff..0x4ba911).
/// Rows are resized across into a picture as wide as the output and as
/// tall as the surface, then its columns down, both passes reading their
/// sources at the across filter's spacing ([`shared_contribution`]). The
/// output can come out a pixel longer than the cell when the requested
/// scale rounds up; the map cell keeps its top-left `cell` pixels. The
/// port resizes a column at a time, so it keeps one column of the across
/// pass's picture and the cell, not the whole picture. The cell's words,
/// all `key` when the surface or the cell is empty or the surface's area
/// overflows; none when the cell's area overflows.
pub(super) fn resize_into_cell(
    surface: &[u16],
    [width, height]: [usize; 2],
    key: u16,
    [cell_w, cell_h]: [usize; 2],
) -> Vec<u16> {
    let Some(cell_area) = cell_w.checked_mul(cell_h) else {
        return Vec::new();
    };
    let mut cell = vec![key; cell_area];
    if width == 0
        || height == 0
        || cell_area == 0
        || width
            .checked_mul(height)
            .is_none_or(|area| surface.len() < area)
    {
        return cell;
    }
    let requested = |dst: usize, src: usize| (dst as f64 / src as f64) as f32;
    let (x_request, y_request) = (requested(cell_w, width), requested(cell_h, height));
    if x_request < LEAST_SCALE || y_request < LEAST_SCALE {
        return cell;
    }
    let (dst_w, dst_h) = (side(width, x_request), side(height, y_request));
    let axis_scale = |dst: usize, src: usize| (dst as f64 / f64::from(src as f32)) as f32;
    let (x_scale, y_scale) = (axis_scale(dst_w, width), axis_scale(dst_h, height));
    if x_scale == 0.0 || y_scale == 0.0 {
        return cell;
    }
    let spacing = slot_spacing(x_scale);
    let mut column = vec![key; height];
    for x in 0..dst_w.min(cell_w) {
        let across = shared_contribution(x, dst_w, width, x_scale, spacing);
        for (y, word) in column.iter_mut().enumerate() {
            let row = &surface[y * width..(y + 1) * width];
            *word = filtered(&across, key, |n| row[n]);
        }
        for y in 0..dst_h.min(cell_h) {
            let down = shared_contribution(y, dst_h, height, y_scale, spacing);
            cell[y * cell_w + x] = filtered(&down, key, |n| column[n]);
        }
    }
    cell
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: u16 = 0xf81f;

    #[test]
    fn a_flat_picture_stays_flat_at_the_cell_size() {
        let colour = pack_565([200, 120, 40]);
        let cell = resize_into_cell(&vec![colour; 320 * 240], [320, 240], KEY, [160, 120]);
        assert_eq!(cell.len(), 160 * 120);
        assert!(cell.iter().all(|&p| p == colour));
    }

    #[test]
    fn the_key_adds_no_weight_and_fills_where_the_picture_is_mostly_key() {
        // Left half drawn, right half key: the drawn colour keeps its value
        // up to the edge (key pixels are skipped, the weights renormalized),
        // and the right side takes the key.
        let colour = pack_565([96, 160, 64]);
        let (w, h) = (64, 8);
        let surface: Vec<u16> = (0..w * h)
            .map(|i| if i % w < w / 2 { colour } else { KEY })
            .collect();
        let cell = resize_into_cell(&surface, [w, h], KEY, [32, 4]);
        for y in 0..4 {
            let row = &cell[y * 32..(y + 1) * 32];
            assert!(row[..16].iter().all(|&p| p == colour), "row {y}: {row:x?}");
            assert!(row[17..].iter().all(|&p| p == KEY), "row {y}: {row:x?}");
        }
    }

    #[test]
    fn a_lone_drawn_pixel_under_the_least_weight_takes_the_key() {
        let mut surface = vec![KEY; 16 * 16];
        surface[8 * 16 + 8] = pack_565([255, 255, 255]);
        let cell = resize_into_cell(&surface, [16, 16], KEY, [4, 4]);
        assert!(cell.iter().all(|&p| p == KEY), "{cell:x?}");
    }

    #[test]
    fn colours_blend_with_the_cubic_and_round_to_the_nearest() {
        // Alternating black and white columns halved across: each output
        // pixel centres on an even (black) column, weighting it 1/2 and its
        // white neighbours 1/4 each: half of white's top-aligned bits.
        let white = pack_565([255, 255, 255]);
        let surface: Vec<u16> = (0..8 * 2)
            .map(|i| if i % 2 == 0 { 0 } else { white })
            .collect();
        let cell = resize_into_cell(&surface, [8, 2], KEY, [4, 2]);
        let grey = pack_565([124, 126, 124]);
        assert_eq!(cell[1], grey, "{cell:x?}");
    }

    /// The one buffer 0x4ba79c lays every pixel's sources out in, built
    /// in order and read back (0x4bab10), as `sims-render` ports it.
    fn eager_shared(dst: usize, src: usize, scale: f32, spacing: usize) -> Vec<Vec<(usize, f32)>> {
        let rows: Vec<_> = (0..dst).map(|i| contribution(i, src, scale)).collect();
        let mut buffer = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let start = i * spacing;
            if buffer.len() < start + row.len() {
                buffer.resize(start + row.len(), (0, 0.0));
            }
            buffer[start..start + row.len()].copy_from_slice(row);
        }
        rows.iter()
            .enumerate()
            .map(|(i, row)| buffer[i * spacing..i * spacing + row.len()].to_vec())
            .collect()
    }

    #[test]
    fn the_down_pass_reads_its_sources_at_the_across_spacing() {
        // Across at a half (spacing 5) and down at a third (7 sources
        // each): the down pass's sources overlap, as 0x4ba79c's do.
        let spacing = slot_spacing(0.5);
        assert_eq!(spacing, 5);
        let own: Vec<_> = (0..3).map(|i| contribution(i, 9, 1.0 / 3.0)).collect();
        assert!(own.iter().all(|row| row.len() > spacing));
        let shared: Vec<_> = (0..3)
            .map(|i| shared_contribution(i, 3, 9, 1.0 / 3.0, spacing))
            .collect();
        assert_eq!(shared[2], own[2], "the last pixel keeps its sources");
        assert_ne!(
            shared[0], own[0],
            "pixel 0's tail is overwritten by pixel 1's head"
        );
        assert_eq!(shared[0][..spacing], own[0][..spacing]);
        assert_eq!(shared[0][spacing..], own[1][..own[0].len() - spacing]);
    }

    #[test]
    fn per_pixel_sharing_matches_the_one_buffer() {
        for &(dst, src, spacing) in &[
            (3, 9, 5),
            (5, 17, 3),
            (7, 40, 3),
            (4, 4, 3),
            (9, 3, 3),
            (6, 25, 4),
        ] {
            let scale = (dst as f64 / f64::from(src as f32)) as f32;
            let lazy: Vec<_> = (0..dst)
                .map(|i| shared_contribution(i, dst, src, scale, spacing))
                .collect();
            assert_eq!(
                lazy,
                eager_shared(dst, src, scale, spacing),
                "{dst} of {src} at {spacing}"
            );
        }
    }

    #[test]
    fn a_long_thin_cell_needs_no_axis_long_table() {
        // One row a million pixels long from a 4×2 picture: the column
        // at a time resize keeps a 2-pixel column, not a million-wide one.
        let colour = pack_565([40, 80, 120]);
        let cell = resize_into_cell(&[colour; 8], [4, 2], KEY, [1 << 20, 1]);
        assert_eq!(cell.len(), 1 << 20);
        assert!(cell.iter().all(|&p| p == colour));
    }

    #[test]
    fn the_output_side_is_the_ceiling_and_the_cell_clips_it() {
        assert_eq!(side(320, 0.5), 160);
        assert_eq!(side(3, 0.5), 2);
        // A requested scale that rounds up makes one pixel more, clipped.
        assert_eq!(side(7, (3.0f64 / 7.0) as f32), 4);
        let colour = pack_565([8, 8, 8]);
        let cell = resize_into_cell(&[colour; 7 * 3], [7, 3], KEY, [3, 1]);
        assert_eq!(cell, vec![colour; 3]);
    }

    #[test]
    fn overflowing_sides_are_refused_without_a_panic() {
        assert_eq!(
            resize_into_cell(&[], [usize::MAX, 2], KEY, [2, 2]),
            vec![KEY; 4]
        );
        assert!(resize_into_cell(&[1], [1, 1], KEY, [usize::MAX, 2]).is_empty());
    }

    #[test]
    fn an_empty_surface_or_cell_is_all_key() {
        assert_eq!(resize_into_cell(&[], [0, 0], KEY, [2, 2]), vec![KEY; 4]);
        assert!(resize_into_cell(&[1, 2], [2, 1], KEY, [0, 3]).is_empty());
    }
}
