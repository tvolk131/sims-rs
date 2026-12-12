//! Rasterizing a view: the palette, shading, box rotation and filled quads and triangles.

use super::*;

/// Quantizes RGB to 5-6-5 color space and deduplicates entries in a 256-entry palette.
pub(super) struct PaletteBuilder {
    pub(super) colors: Vec<[u8; 3]>,
    index: BTreeMap<[u8; 3], u8>,
}

impl PaletteBuilder {
    pub(super) fn new() -> Self {
        // Reserve index 0 as transparent key color.
        let mut index = BTreeMap::new();
        index.insert([0, 0, 0], 0);
        Self {
            colors: vec![[0, 0, 0]],
            index,
        }
    }

    fn quantize_565(rgb: [u8; 3]) -> [u8; 3] {
        let r = (rgb[0] & 0xF8) | (rgb[0] >> 5);
        let g = (rgb[1] & 0xFC) | (rgb[1] >> 6);
        let b = (rgb[2] & 0xF8) | (rgb[2] >> 5);
        [r, g, b]
    }

    fn intern(&mut self, rgb: [u8; 3]) -> u8 {
        let q = Self::quantize_565(rgb);
        if let Some(&idx) = self.index.get(&q) {
            return idx;
        }
        if self.colors.len() < 256 {
            let idx = self.colors.len() as u8;
            self.colors.push(q);
            self.index.insert(q, idx);
            return idx;
        }
        // Fallback: nearest existing palette entry (excluding transparent index 0).
        let mut best_idx = 1u8;
        let mut best_dist = i32::MAX;
        for (i, c) in self.colors.iter().enumerate().skip(1) {
            let dr = i32::from(c[0]) - i32::from(q[0]);
            let dg = i32::from(c[1]) - i32::from(q[1]);
            let db = i32::from(c[2]) - i32::from(q[2]);
            let dist = dr * dr + dg * dg + db * db;
            if dist < best_dist {
                best_dist = dist;
                best_idx = i as u8;
            }
        }
        best_idx
    }
}

pub(super) fn shade(rgb: [u8; 3], factor_num: u16, factor_den: u16) -> [u8; 3] {
    let scale = |c: u8| ((u16::from(c) * factor_num / factor_den).min(255)) as u8;
    [scale(rgb[0]), scale(rgb[1]), scale(rgb[2])]
}

fn rotate_box(b: IsoBox, dir_idx: usize) -> IsoBox {
    let corners = [
        [b.min[0], b.min[1]],
        [b.max[0], b.min[1]],
        [b.min[0], b.max[1]],
        [b.max[0], b.max[1]],
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for [x, y] in corners {
        let (rx, ry) = match dir_idx & 3 {
            0 => (x, y),
            1 => (-y, x),
            2 => (-x, -y),
            _ => (y, -x),
        };
        if rx < min_x {
            min_x = rx;
        }
        if rx > max_x {
            max_x = rx;
        }
        if ry < min_y {
            min_y = ry;
        }
        if ry > max_y {
            max_y = ry;
        }
    }
    IsoBox {
        min: [min_x, min_y, b.min[2]],
        max: [max_x, max_y, b.max[2]],
        base_rgb: b.base_rgb,
    }
}

pub(super) fn rasterize_view(
    boxes: &[IsoBox],
    dir_idx: usize,
    zoom: u32,
    palt_id: u16,
    palette: &mut PaletteBuilder,
) -> (Spr2Frame, f32) {
    // Tile pixel scales matching Sims 1 zooms: far=32x16, mid=64x32, near=128x64.
    let (base_width, base_height, half_w, half_h, z_scale) = match zoom {
        1 => (32usize, 36usize, 16.0f32, 8.0f32, 24.0f32),
        2 => (64usize, 72usize, 32.0f32, 16.0f32, 48.0f32),
        _ => (128usize, 144usize, 64.0f32, 32.0f32, 96.0f32),
    };

    // Measure projected bounds across all 4 rotations so tall or wide shapes (Fridge,
    // Shower, etc.) never clip any pixel on any rotation or zoom level.
    let mut min_rel_x = f32::INFINITY;
    let mut max_rel_x = f32::NEG_INFINITY;
    let mut min_rel_y = f32::INFINITY;
    let mut max_rel_y = f32::NEG_INFINITY;
    for r in 0..4 {
        for &orig in boxes {
            let b = rotate_box(orig, r);
            for &x in &[b.min[0], b.max[0]] {
                for &y in &[b.min[1], b.max[1]] {
                    for &z in &[b.min[2], b.max[2]] {
                        let rx = (x - y) * half_w;
                        let ry = (x + y) * half_h - z * z_scale;
                        min_rel_x = min_rel_x.min(rx);
                        max_rel_x = max_rel_x.max(rx);
                        min_rel_y = min_rel_y.min(ry);
                        max_rel_y = max_rel_y.max(ry);
                    }
                }
            }
        }
    }
    let pad = (zoom as f32) * 2.0 + 2.0;
    let needed_half_w = libm::ceilf(min_rel_x.abs().max(max_rel_x.abs()) + pad) as usize;
    let width = base_width.max(needed_half_w * 2);
    let base_origin_y = (base_height as f32) * 0.78;
    let needed_above = libm::ceilf((-min_rel_y).max(0.0) + pad);
    let needed_below = libm::ceilf(max_rel_y.max(0.0) + pad);
    let origin_y = base_origin_y.max(needed_above);
    let height = base_height.max(libm::ceilf(origin_y + needed_below) as usize);
    let origin_x = (width as f32) * 0.5;

    let mut pixels = vec![
        Spr2Pixel {
            color: 0,
            depth: 255,
            alpha: 0,
        };
        width * height
    ];

    let project = |x: f32, y: f32, z: f32| -> (f32, f32, u8) {
        let sx = origin_x + (x - y) * half_w;
        let sy = origin_y + (x + y) * half_h - z * z_scale;
        // Smaller depth = closer to camera (larger x + y + z*0.5 is closer).
        let raw_depth = 160.0 - ((x + y) * 48.0 + z * 28.0);
        let depth = raw_depth.clamp(8.0, 250.0) as u8;
        (sx, sy, depth)
    };

    for &orig in boxes {
        let b = rotate_box(orig, dir_idx);
        let top_col = palette.intern(shade(b.base_rgb, 112, 100));
        let left_col = palette.intern(shade(b.base_rgb, 86, 100));
        let right_col = palette.intern(shade(b.base_rgb, 68, 100));

        // Top face: z = max[2]
        let p_t0 = project(b.min[0], b.min[1], b.max[2]);
        let p_t1 = project(b.max[0], b.min[1], b.max[2]);
        let p_t2 = project(b.max[0], b.max[1], b.max[2]);
        let p_t3 = project(b.min[0], b.max[1], b.max[2]);
        fill_quad(
            &mut pixels,
            width,
            height,
            [p_t0, p_t1, p_t2, p_t3],
            top_col,
        );

        // Front-left face: y = max[1] (faces +y -> screen bottom-left)
        let p_l0 = project(b.min[0], b.max[1], b.max[2]);
        let p_l1 = project(b.max[0], b.max[1], b.max[2]);
        let p_l2 = project(b.max[0], b.max[1], b.min[2]);
        let p_l3 = project(b.min[0], b.max[1], b.min[2]);
        fill_quad(
            &mut pixels,
            width,
            height,
            [p_l0, p_l1, p_l2, p_l3],
            left_col,
        );

        // Front-right face: x = max[0] (faces +x -> screen bottom-right)
        let p_r0 = project(b.max[0], b.min[1], b.max[2]);
        let p_r1 = project(b.max[0], b.max[1], b.max[2]);
        let p_r2 = project(b.max[0], b.max[1], b.min[2]);
        let p_r3 = project(b.max[0], b.min[1], b.min[2]);
        fill_quad(
            &mut pixels,
            width,
            height,
            [p_r0, p_r1, p_r2, p_r3],
            right_col,
        );
    }

    // Soften silhouette perimeter pixels to 5-bit alpha 24 for clean alpha channel coverage.
    let snapshot = pixels.clone();
    for y in 1..height.saturating_sub(1) {
        for x in 1..width.saturating_sub(1) {
            let idx = y * width + x;
            if snapshot[idx].alpha == 31 {
                let neighbors_empty = snapshot[idx - 1].alpha == 0
                    || snapshot[idx + 1].alpha == 0
                    || snapshot[idx - width].alpha == 0
                    || snapshot[idx + width].alpha == 0;
                if neighbors_empty {
                    pixels[idx].alpha = 26;
                }
            }
        }
    }

    (
        Spr2Frame {
            width: width as u16,
            height: height as u16,
            flags: 0x07, // color + z-buffer + alpha
            palette_id: palt_id,
            transparent_index: 0,
            x: 0,
            y: 0,
            pixels,
        },
        origin_y,
    )
}

fn fill_quad(
    pixels: &mut [Spr2Pixel],
    width: usize,
    height: usize,
    quad: [(f32, f32, u8); 4],
    color: u8,
) {
    fill_triangle(pixels, width, height, quad[0], quad[1], quad[2], color);
    fill_triangle(pixels, width, height, quad[0], quad[2], quad[3], color);
}

fn fill_triangle(
    pixels: &mut [Spr2Pixel],
    width: usize,
    height: usize,
    v0: (f32, f32, u8),
    v1: (f32, f32, u8),
    v2: (f32, f32, u8),
    color: u8,
) {
    let min_x = libm::floorf(v0.0.min(v1.0).min(v2.0)).max(0.0) as usize;
    let max_x = (libm::ceilf(v0.0.max(v1.0).max(v2.0)) as usize).min(width.saturating_sub(1));
    let min_y = libm::floorf(v0.1.min(v1.1).min(v2.1)).max(0.0) as usize;
    let max_y = (libm::ceilf(v0.1.max(v1.1).max(v2.1)) as usize).min(height.saturating_sub(1));

    let edge = |a: (f32, f32), b: (f32, f32), p: (f32, f32)| -> f32 {
        (p.0 - a.0) * (b.1 - a.1) - (p.1 - a.1) * (b.0 - a.0)
    };
    let area = edge((v0.0, v0.1), (v1.0, v1.1), (v2.0, v2.1));
    if libm::fabsf(area) < 1e-4 {
        return;
    }
    let inv_area = 1.0 / area;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = edge((v1.0, v1.1), (v2.0, v2.1), p) * inv_area;
            let w1 = edge((v2.0, v2.1), (v0.0, v0.1), p) * inv_area;
            let w2 = edge((v0.0, v0.1), (v1.0, v1.1), p) * inv_area;
            if w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4 {
                let z = (w0 * f32::from(v0.2) + w1 * f32::from(v1.2) + w2 * f32::from(v2.2))
                    .clamp(0.0, 254.0) as u8;
                let idx = y * width + x;
                if pixels[idx].alpha == 0 || z <= pixels[idx].depth {
                    pixels[idx] = Spr2Pixel {
                        color,
                        depth: z,
                        alpha: 31,
                    };
                }
            }
        }
    }
}
