//! The original's color-keyed image resampler (`0x4ba778` → `0x4ba79c`),
//! used to shrink a piece of interface art before it is drawn, as the
//! portrait badges are (0x51eafd).
//!
//! The routine has two modes. Without an alpha plane, an output pixel
//! whose surviving weight is below 0.46875 (`[0x668820]`) is keyed; that
//! mode, fixed at half size, is ported for the neighborhood map
//! (`sims_render::neighborhood::resample_half_565`). With one (its fifth
//! argument set, as the badges set it at `0x51ebc6`), only a pixel with no
//! surviving weight at all is keyed (`0x4bae25`, `0x4bb282`), and the
//! second pass stores the surviving weight as the pixel's alpha
//! (`0x4bb2df..0x4bb31e`), so the edges blend. This is that mode.

use sims_formats::bitmap::Image;

/// A 5-6-5 pixel, or `None` for the color key the original skips.
type Pixel = Option<u16>;

/// The interface's color key, magenta, in 5-6-5. The original compares
/// each input's packed color with it (`0x4bad8e`, `0x4bb1ec`), so a color
/// that only quantizes to it is keyed too.
const KEY_565: u16 = 0xf81f;

/// The largest side a scaled image may have: the largest image the
/// install holds is 1024 pixels wide.
const MAX_SIDE: usize = 4096;

/// `p` unless it is the color key.
fn unkeyed(p: Pixel) -> Pixel {
    p.filter(|&p| p != KEY_565)
}

/// Packs 8-bit RGB into 5-6-5 (`0x49f0ae`).
fn pack([r, g, b]: [u8; 3]) -> u16 {
    (u16::from(r & 0xf8) << 8) | (u16::from(g & 0xfc) << 3) | (u16::from(b) >> 3)
}

/// Unpacks 5-6-5 to top-aligned 8-bit RGB, low bits zero (`0x438ef6`).
fn unpack(p: u16) -> [u8; 3] {
    [
        ((p >> 8) & 0xf8) as u8,
        ((p >> 3) & 0xfc) as u8,
        ((p << 3) & 0xf8) as u8,
    ]
}

/// Widens 5-6-5 to full-range 8-bit RGB for drawing.
fn widen(p: u16) -> [u8; 3] {
    let (r, g, b) = ((p >> 11) as u8 & 31, (p >> 5) as u8 & 63, p as u8 & 31);
    [
        (r << 3) | (r >> 2),
        (g << 2) | (g >> 4),
        (b << 3) | (b >> 2),
    ]
}

/// Rounds to nearest, halves away from zero (`__ftol` after `fadd 0.5`).
fn round(v: f64) -> i32 {
    if v >= 0.0 {
        (v + 0.5) as i32
    } else {
        (v - 0.5) as i32
    }
}

/// Folds an out-of-range tap back into `0..len` by reflection.
fn reflect(mut k: i32, len: usize) -> usize {
    let Ok(n) = i32::try_from(len) else {
        return 0;
    };
    if n <= 1 {
        return 0;
    }
    while k < 0 || k >= n {
        if k < 0 {
            k = k.saturating_neg();
        }
        if k >= n {
            k = 2 * n - k - 2;
        }
    }
    k as usize
}

/// The taps and weights of each of `dst` outputs over `src` inputs: the
/// Hermite kernel `(2t − 3)t² + 1` widened by the shrink, normalized.
fn contributions(src: usize, dst: usize) -> Vec<Vec<(usize, f32)>> {
    let scale = dst as f32 / src as f32;
    let width = if scale < 1.0 { 1.0 / scale } else { 1.0 };
    let fscale = 1.0 / width;
    (0..dst)
        .map(|i| {
            let center = i as f32 / scale;
            let left = round(libm::ceil(f64::from(center - width)));
            let right = round(libm::floor(f64::from(center + width)));
            let mut taps: Vec<(usize, f32)> = (left..=right)
                .map(|j| {
                    let t = ((center - j as f32) * fscale).abs();
                    let weight = if t < 1.0 {
                        ((2.0 * t - 3.0) * t * t + 1.0) * fscale
                    } else {
                        0.0
                    };
                    (reflect(j, src), weight)
                })
                .collect();
            let sum: f64 = taps.iter().map(|&(_, w)| f64::from(w)).sum();
            if sum > 1e-12 {
                let inv = (1.0 / sum) as f32;
                for (_, w) in &mut taps {
                    *w *= inv;
                }
            }
            taps
        })
        .collect()
}

/// One output pixel from `taps` over `fetch`, skipping keyed inputs: its
/// color, the surviving inputs' average, and the weight that survived;
/// keyed when none did.
fn filter(taps: &[(usize, f32)], fetch: impl Fn(usize) -> Pixel) -> (Pixel, f32) {
    let (mut r, mut g, mut b, mut w) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for &(k, weight) in taps {
        let Some(p) = fetch(k) else { continue };
        let [pr, pg, pb] = unpack(p);
        r += f32::from(pr) * weight;
        g += f32::from(pg) * weight;
        b += f32::from(pb) * weight;
        w += weight;
    }
    if w == 0.0 {
        return (None, 0.0);
    }
    let inv = 1.0 / w;
    let channel = |c: f32| (c * inv + 0.5).clamp(0.0, 255.0) as u8;
    (Some(pack([channel(r), channel(g), channel(b)])), w)
}

/// The alpha a surviving weight stores (`0x4bb2df..0x4bb31e`): `w × 255`
/// rounded, 0 below 0 and 255 above 255.
fn alpha(w: f32) -> u8 {
    let a = w * 255.0;
    if a < 0.0 {
        0
    } else if a > 255.0 {
        255
    } else {
        (a + 0.5) as u8
    }
}

/// `image` scaled by `scale` as the original scales interface art with an
/// alpha plane: the size is `ceil(side × scale)` each way, rows then
/// columns are filtered in 5-6-5, transparent pixels are the color key
/// and skipped as inputs, an output is keyed only when nothing survives,
/// and its alpha is the weight that survived the column pass. A pixel that
/// packs to the key, in the source, between the passes or in the result,
/// is keyed. `None` for an empty image or result, a scale that is not a
/// positive finite number, or a result wider or taller than 4096.
pub fn scale(image: &Image, scale: f64) -> Option<Image> {
    let (w, h) = (image.width as usize, image.height as usize);
    let pixels = w.checked_mul(h)?;
    if pixels == 0 || image.rgba.len() < pixels.checked_mul(4)? {
        return None;
    }
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let size = |side: usize| {
        let side = libm::ceil(side as f64 * scale);
        (side >= 1.0 && side <= MAX_SIDE as f64).then(|| round(side) as usize)
    };
    let (dw, dh) = (size(w)?, size(h)?);
    let src: Vec<Pixel> = image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .take(pixels)
        .map(|&[r, g, b, a]| unkeyed((a != 0).then(|| pack([r, g, b]))))
        .collect();
    let (cx, cy) = (contributions(w, dw), contributions(h, dh));
    let mut rows = vec![None; dw * h];
    for y in 0..h {
        for (x, taps) in cx.iter().enumerate() {
            rows[y * dw + x] = unkeyed(filter(taps, |k| src[y * w + k]).0);
        }
    }
    let mut rgba = Vec::with_capacity(dw * dh * 4);
    for taps in &cy {
        for x in 0..dw {
            match filter(taps, |k| rows[k * dw + x]) {
                (Some(p), w) if p != KEY_565 => rgba.extend(widen(p).into_iter().chain([alpha(w)])),
                _ => rgba.extend([0; 4]),
            }
        }
    }
    Some(Image {
        width: u32::try_from(dw).ok()?,
        height: u32::try_from(dh).ok()?,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Image {
        Image {
            width,
            height,
            rgba: rgba.repeat((width * height) as usize),
        }
    }

    #[test]
    fn a_career_cell_shrinks_to_the_badges_size() {
        let badge = scale(&solid(28, 22, [255, 255, 255, 255]), 0.75).unwrap();
        assert_eq!([badge.width, badge.height], [21, 17]);
        // A flat color stays flat (5-6-5 white widens back to white).
        assert!(badge.rgba.as_chunks::<4>().0.iter().all(|&p| p == [255; 4]));
    }

    #[test]
    fn keyed_pixels_are_not_blended_in_and_edges_fade() {
        let mut image = solid(28, 22, [0, 0, 0, 0]);
        // A 4 by 4 red block in the middle.
        for y in 9..13 {
            for x in 12..16 {
                let at = (y * 28 + x) * 4;
                image.rgba[at..at + 4].copy_from_slice(&[255, 0, 0, 255]);
            }
        }
        let badge = scale(&image, 0.75).unwrap();
        let pixels = badge.rgba.as_chunks::<4>().0;
        assert_eq!(pixels[0], [0; 4], "the corner stays keyed");
        let drawn: Vec<_> = pixels.iter().filter(|p| p[3] != 0).collect();
        // No black from the keyed surround bleeds into the red.
        assert!(drawn.iter().all(|p| p[..3] == [255, 0, 0]), "{drawn:?}");
        // The block's middle is opaque and its rim partly transparent.
        assert!(drawn.iter().any(|p| p[3] == 255));
        assert!(drawn.iter().any(|p| p[3] < 128));
    }

    #[test]
    fn empty_images_and_bad_scales_give_nothing() {
        assert!(scale(&solid(0, 4, [0; 4]), 0.75).is_none());
        assert!(scale(&solid(4, 4, [0; 4]), 0.0).is_none());
        assert!(scale(&solid(4, 4, [0; 4]), f64::NAN).is_none());
        assert!(scale(&solid(1, 1, [0; 4]), f64::INFINITY).is_none());
        assert!(scale(&solid(1, 1, [0; 4]), 1e9).is_none());
        assert!(scale(&solid(1, 1, [0; 4]), -1.0).is_none());
    }

    #[test]
    fn a_color_that_packs_to_the_key_is_keyed() {
        // Opaque, but 5-6-5 magenta all the same.
        let badge = scale(&solid(28, 22, [250, 1, 250, 255]), 0.75).unwrap();
        assert!(badge.rgba.as_chunks::<4>().0.iter().all(|&p| p == [0; 4]));
    }
}
