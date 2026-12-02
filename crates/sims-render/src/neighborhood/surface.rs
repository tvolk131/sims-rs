//! 5-6-5 surfaces: thumbnail metrics, packing and widening pixels, halving a
//! surface, and brightening a pixel.

use super::*;

/// Five signed 32-bit integers stored in a house file's `THMB` chunk (`0x4e279f`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThmbMetrics {
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub anchor_y_extra: i32,
    pub dx_extra: i32,
    pub dy_extra: i32,
}

impl ThmbMetrics {
    /// Fallback sentinel when a `HouseXX.iff` lacks a `THMB` chunk (`0x4e27da`).
    pub const CENTERED: Self = Self {
        anchor_x: THMB_CENTER_SENTINEL,
        anchor_y: THMB_CENTER_SENTINEL,
        anchor_y_extra: THMB_CENTER_SENTINEL,
        dx_extra: THMB_CENTER_SENTINEL,
        dy_extra: THMB_CENTER_SENTINEL,
    };

    /// Parses a `THMB` payload (`5 × i32` little-endian), zero-filling any
    /// trailing bytes when fewer than 20 bytes are present (`0x4e279f..0x4e27c6`).
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut buf = [0u8; 20];
        let len = bytes.len().min(buf.len());
        buf[..len].copy_from_slice(&bytes[..len]);
        let read = |i: usize| i32::from_le_bytes(buf[i..i + 4].try_into().unwrap());
        Ok(Self {
            anchor_x: read(0),
            anchor_y: read(4),
            anchor_y_extra: read(8),
            dx_extra: read(12),
            dy_extra: read(16),
        })
    }

    /// Halves all five fields toward zero (`cdq; sub eax, edx; sar eax, 1` at
    /// `0x4e285a..0x4e288e`) when a lot falls back from a present `THMB 512`
    /// chunk to half-scale. Missing chunks take the separate sentinel path at
    /// `0x4e2952` and do not call `halved`.
    pub fn halved(self) -> Self {
        Self {
            anchor_x: self.anchor_x / 2,
            anchor_y: self.anchor_y / 2,
            anchor_y_extra: self.anchor_y_extra / 2,
            dx_extra: self.dx_extra / 2,
            dy_extra: self.dy_extra / 2,
        }
    }
}

/// A 16-bit 5-6-5 color-keyed bitmap surface, matching the native surface
/// representation used by `cWinLot` (`0x54e35b`), the 0.5× resampler
/// (`0x4ba79c`), and the highlight pass (`0x54f28f`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Surface565 {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u16>,
}

impl Surface565 {
    /// Allocates a `width × height` surface filled with `color`.
    /// Returns an empty `0×0` surface if `width * height` overflows or exceeds
    /// [`MAX_SURFACE_PIXELS`].
    pub fn filled(width: usize, height: usize, color: u16) -> Self {
        let Some(len) = width
            .checked_mul(height)
            .filter(|&n| n <= MAX_SURFACE_PIXELS)
        else {
            return Self {
                width: 0,
                height: 0,
                pixels: Vec::new(),
            };
        };
        Self {
            width,
            height,
            pixels: vec![color; len],
        }
    }

    /// Converts a decoded `sims_formats::bitmap::Image` to 16-bit 5-6-5.
    /// Returns an empty `0×0` surface if the image's dimensions overflow,
    /// exceed [`MAX_SURFACE_PIXELS`], or disagree with its `rgba` buffer.
    pub fn from_bitmap(image: &BitmapImage) -> Self {
        let width = image.width as usize;
        let height = image.height as usize;
        let Some(len) = width
            .checked_mul(height)
            .filter(|&n| n <= MAX_SURFACE_PIXELS)
        else {
            return Self {
                width: 0,
                height: 0,
                pixels: Vec::new(),
            };
        };
        if len.checked_mul(4) != Some(image.rgba.len()) {
            return Self {
                width: 0,
                height: 0,
                pixels: Vec::new(),
            };
        }
        let mut pixels = Vec::with_capacity(len);
        for px in image.rgba.as_chunks::<4>().0 {
            if px[3] == 0 {
                pixels.push(COLOR_KEY_565);
            } else {
                pixels.push(pack_565([px[0], px[1], px[2]]));
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    /// Returns the 5-6-5 pixel at `(x, y)` if in bounds and valid.
    pub fn get(&self, x: usize, y: usize) -> Option<u16> {
        if !self.is_valid() || x >= self.width || y >= self.height {
            return None;
        }
        let idx = y.checked_mul(self.width)?.checked_add(x)?;
        self.pixels.get(idx).copied()
    }

    /// Blits `src` onto `self` at `(dx, dy)` skipping [`COLOR_KEY_565`].
    pub(super) fn blit_keyed(&mut self, src: &Surface565, dx: i64, dy: i64) {
        if !self.is_valid() || !src.is_valid() {
            return;
        }
        let (sw, sh) = (src.width as i64, src.height as i64);
        let (dw, dh) = (self.width as i64, self.height as i64);
        let x0 = dx.clamp(0, dw);
        let y0 = dy.clamp(0, dh);
        let x1 = dx.saturating_add(sw).clamp(x0, dw);
        let y1 = dy.saturating_add(sh).clamp(y0, dh);
        for py in y0..y1 {
            let sy = (py - dy) as usize;
            let dst_row = py as usize * self.width;
            let src_row = sy * src.width;
            for px in x0..x1 {
                let sx = (px - dx) as usize;
                let pixel = src.pixels[src_row + sx];
                if pixel != COLOR_KEY_565 {
                    self.pixels[dst_row + px as usize] = pixel;
                }
            }
        }
    }

    /// Whether `pixels` has at least `width * height` entries without overflow
    /// and within [`MAX_SURFACE_PIXELS`].
    pub fn is_valid(&self) -> bool {
        self.width
            .checked_mul(self.height)
            .is_some_and(|n| n <= MAX_SURFACE_PIXELS && self.pixels.len() >= n)
    }
}

/// Packs 8-bit RGB into native 16-bit 5-6-5 (`0x49f0ae`, `0x4bb479`).
#[inline]
pub fn pack_565([r, g, b]: [u8; 3]) -> u16 {
    ((u16::from(r & 0xf8)) << 8) | ((u16::from(g & 0xfc)) << 3) | (u16::from(b) >> 3)
}

/// Unpacks 16-bit 5-6-5 to top-aligned 8-bit RGB (`0x438ef6`: low bits zero).
/// Used internally by `0x4ba79c` (resampler) and `0x49bbfe` (YIQ brighten).
#[inline]
pub fn unpack_565_top(p: u16) -> [u8; 3] {
    [
        ((p >> 8) & 0xf8) as u8,
        ((p >> 3) & 0xfc) as u8,
        ((p << 3) & 0xf8) as u8,
    ]
}

/// Widens 16-bit 5-6-5 to full-range 8-bit RGB matching [`quantize565`].
#[inline]
pub fn widen_565(p: u16) -> [u8; 3] {
    let r5 = ((p >> 11) & 0x1f) as u8;
    let g6 = ((p >> 5) & 0x3f) as u8;
    let b5 = (p & 0x1f) as u8;
    [
        (r5 << 3) | (r5 >> 2),
        (g6 << 2) | (g6 >> 4),
        (b5 << 3) | (b5 >> 2),
    ]
}

/// Native 0.5× separable Hermite image resampler (`0x4ba778` -> `0x4ba79c`).
///
/// Reproduces `Sims.exe` instruction-for-instruction:
/// - `dst_w = ceil(src_w * 0.5)`, `dst_h = ceil(src_h * 0.5)` (`0x636b98`)
/// - Hermite kernel `(2t - 3)t^2 + 1` for `|t| < 1`, reflection boundary
/// - Two passes (horizontal then vertical) in 16-bit 5-6-5, skipping
///   [`COLOR_KEY_565`] and emitting [`COLOR_KEY_565`] whenever surviving weight
///   is below `0.46875` (`0x668820`).
pub fn resample_half_565(src: &Surface565) -> Surface565 {
    if src.width == 0 || src.height == 0 || !src.is_valid() {
        return Surface565::filled(0, 0, COLOR_KEY_565);
    }

    let round_ftol = |v: f64| -> i32 {
        if v >= 0.0 {
            (v + 0.5) as i32
        } else {
            (v - 0.5) as i32
        }
    };

    let dst_w = round_ftol(libm::ceil(src.width as f64 * 0.5)).max(1) as usize;
    let dst_h = round_ftol(libm::ceil(src.height as f64 * 0.5)).max(1) as usize;
    let sx = dst_w as f32 / src.width as f32;
    let sy = dst_h as f32 / src.height as f32;

    let build_contrib = |src_len: usize, dst_len: usize, scale: f32| -> Vec<Vec<(usize, f32)>> {
        let width = if scale < 1.0 { 1.0 / scale } else { 1.0 };
        let fscale = 1.0 / width;
        let mut table = Vec::with_capacity(dst_len);
        for i in 0..dst_len {
            let center = i as f32 / scale;
            let left = round_ftol(libm::ceil(f64::from(center - width)));
            let right = round_ftol(libm::floor(f64::from(center + width)));
            let mut items = Vec::new();
            let mut wsum = 0.0f64;
            for j in left..=right {
                let t = ((center - j as f32) * fscale).abs();
                let wt = if t < 1.0 {
                    ((2.0 * t - 3.0) * t * t + 1.0) * fscale
                } else {
                    0.0
                };
                wsum += f64::from(wt);
                let idx = reflect_index(j, src_len);
                items.push((idx, wt));
            }
            if wsum > 1e-12 {
                let inv = (1.0 / wsum) as f32;
                for (_, wt) in &mut items {
                    *wt *= inv;
                }
            }
            table.push(items);
        }
        table
    };

    let cx = build_contrib(src.width, dst_w, sx);
    let cy = build_contrib(src.height, dst_h, sy);

    // Horizontal pass: src (w × h) -> tmp (dst_w × h)
    let mut tmp = vec![COLOR_KEY_565; dst_w * src.height];
    for y in 0..src.height {
        let src_row = &src.pixels[y * src.width..(y + 1) * src.width];
        let tmp_row = &mut tmp[y * dst_w..(y + 1) * dst_w];
        for (x, taps) in cx.iter().enumerate() {
            let (mut r, mut g, mut b, mut w) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for &(k, wt) in taps {
                let p = src_row[k];
                if p == COLOR_KEY_565 {
                    continue;
                }
                let [pr, pg, pb] = unpack_565_top(p);
                r += f32::from(pr) * wt;
                g += f32::from(pg) * wt;
                b += f32::from(pb) * wt;
                w += wt;
            }
            if w >= RESAMPLE_WEIGHT_CUTOFF {
                let inv = 1.0 / w;
                tmp_row[x] = pack_565([
                    (r * inv + 0.5).clamp(0.0, 255.0) as u8,
                    (g * inv + 0.5).clamp(0.0, 255.0) as u8,
                    (b * inv + 0.5).clamp(0.0, 255.0) as u8,
                ]);
            }
        }
    }

    // Vertical pass: tmp (dst_w × h) -> out (dst_w × dst_h)
    let mut out = vec![COLOR_KEY_565; dst_w * dst_h];
    for (y, taps) in cy.iter().enumerate() {
        let out_row = &mut out[y * dst_w..(y + 1) * dst_w];
        for x in 0..dst_w {
            let (mut r, mut g, mut b, mut w) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for &(k, wt) in taps {
                let p = tmp[k * dst_w + x];
                if p == COLOR_KEY_565 {
                    continue;
                }
                let [pr, pg, pb] = unpack_565_top(p);
                r += f32::from(pr) * wt;
                g += f32::from(pg) * wt;
                b += f32::from(pb) * wt;
                w += wt;
            }
            if w >= RESAMPLE_WEIGHT_CUTOFF {
                let inv = 1.0 / w;
                out_row[x] = pack_565([
                    (r * inv + 0.5).clamp(0.0, 255.0) as u8,
                    (g * inv + 0.5).clamp(0.0, 255.0) as u8,
                    (b * inv + 0.5).clamp(0.0, 255.0) as u8,
                ]);
            }
        }
    }

    Surface565 {
        width: dst_w,
        height: dst_h,
        pixels: out,
    }
}

fn reflect_index(mut k: i32, len: usize) -> usize {
    if len <= 1 || len > (i32::MAX / 2) as usize {
        return 0;
    }
    let n = len as i32;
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

static BRIGHTEN_HIGHLIGHT_LUT: OnceLock<Box<[u16; 65536]>> = OnceLock::new();

pub(super) fn brighten_highlight_lut() -> &'static [u16; 65536] {
    BRIGHTEN_HIGHLIGHT_LUT.get_or_init(|| {
        let mut table = vec![0u16; 65536].into_boxed_slice();
        for (i, slot) in table.iter_mut().enumerate() {
            *slot = brighten_565_uncached(i as u16, 1.0, HIGHLIGHT_Y_OFFSET);
        }
        table
            .try_into()
            .expect("brighten highlight LUT length is 65536")
    })
}

pub(super) fn brighten_565_uncached(pixel: u16, y_scale: f32, y_offset: f32) -> u16 {
    let [r8, g8, b8] = unpack_565_top(pixel);
    let inv255 = f32::from_bits(0x3b80_8081); // [0x667664] = 1.0 / 255.0
    let rf = f64::from(f32::from(r8) * inv255);
    let gf = f64::from(f32::from(g8) * inv255);
    let bf = f64::from(f32::from(b8) * inv255);

    // 0x49bc4a..0x49bcaa (Y, U/Q, V/I transform with native f64 constants)
    let y = (gf * 0.587 + rf * 0.299 + bf * 0.114) as f32;
    let c1 = (bf * 0.434 - (rf * 0.146 + gf * 0.288)) as f32;
    let c2 = (rf * 0.617 - gf * 0.517 - bf * 0.1) as f32;

    let y2 = f64::from(y * y_scale + y_offset);
    let c1 = f64::from(c1);
    let c2 = f64::from(c2);

    // 0x49bcb5..0x49bd00
    let mut ro = (y2 - c1 * 0.001 + c2 * 1.136) as f32;
    let mut go = (y2 - c1 * 0.396 - c2 * 0.578) as f32;
    let mut bo = (y2 + c1 * 2.041 - c2 * 0.002) as f32;

    ro = ro.clamp(0.0, 1.0);
    go = go.clamp(0.0, 1.0);
    bo = bo.clamp(0.0, 1.0);

    pack_565([
        (ro * 255.0 + 0.5) as u8,
        (go * 255.0 + 0.5) as u8,
        (bo * 255.0 + 0.5) as u8,
    ])
}

/// Native YIQ luminance adjustment (`0x49bbfe`) used by `cWinLot::Highlight`
/// (`0x54f42d..0x54f456`).
pub fn brighten_565(pixel: u16, y_scale: f32, y_offset: f32) -> u16 {
    if y_scale.to_bits() == 1.0f32.to_bits() && y_offset.to_bits() == HIGHLIGHT_Y_OFFSET.to_bits() {
        brighten_highlight_lut()[usize::from(pixel)]
    } else {
        brighten_565_uncached(pixel, y_scale, y_offset)
    }
}
