//! Depth-tested, alpha-blended rasterizing: quads, triangles, lines,
//! brush markers and roof triangles.

use super::*;

fn edge_fn(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

/// Rasterizes a quad split along its native `(0,0)-(1,1)` diagonal (matching
/// `Lot::altitude_at`), alpha-blended and depth-tested against `canvas.depth`.
pub(super) fn raster_quad_blended(
    canvas: &mut Canvas,
    q: [ScreenVertex; 4],
    rgb: [u8; 3],
    alpha: u8,
    write_depth: bool,
) -> usize {
    raster_tri_blended(canvas, [q[0], q[1], q[2]], rgb, alpha, write_depth)
        + raster_tri_blended(canvas, [q[0], q[2], q[3]], rgb, alpha, write_depth)
}

fn is_top_left_edge(ax: f32, ay: f32, bx: f32, by: f32) -> bool {
    (ay == by && bx < ax) || by < ay
}

fn raster_tri_blended(
    canvas: &mut Canvas,
    tri: [ScreenVertex; 3],
    rgb: [u8; 3],
    alpha: u8,
    write_depth: bool,
) -> usize {
    if canvas.width == 0 || canvas.height == 0 || alpha == 0 || !canvas.has_pixel_storage() {
        return 0;
    }
    let [a, mut b, mut c] = tri;
    if !(a.x.is_finite()
        && a.y.is_finite()
        && b.x.is_finite()
        && b.y.is_finite()
        && c.x.is_finite()
        && c.y.is_finite())
    {
        return 0;
    }
    let mut area = edge_fn(a.x, a.y, b.x, b.y, c.x, c.y);
    if area.abs() < 1e-4 {
        return 0;
    }
    if area < 0.0 {
        std::mem::swap(&mut b, &mut c);
        area = -area;
    }
    let inv_area = 1.0 / area;
    let tl0 = is_top_left_edge(b.x, b.y, c.x, c.y);
    let tl1 = is_top_left_edge(c.x, c.y, a.x, a.y);
    let tl2 = is_top_left_edge(a.x, a.y, b.x, b.y);

    let min_x = (a.x.min(b.x).min(c.x).floor() as i64).clamp(0, canvas.width as i64) as usize;
    let max_x = (a.x.max(b.x).max(c.x).ceil() as i64).clamp(0, canvas.width as i64) as usize;
    let min_y = (a.y.min(b.y).min(c.y).floor() as i64).clamp(0, canvas.height as i64) as usize;
    let max_y = (a.y.max(b.y).max(c.y).ceil() as i64).clamp(0, canvas.height as i64) as usize;
    if min_x >= max_x || min_y >= max_y {
        return 0;
    }

    let width = canvas.width;
    let mut written = 0usize;
    for py in min_y..max_y {
        let cy = py as f32 + 0.5;
        let row = py * width;
        for px in min_x..max_x {
            let cx = px as f32 + 0.5;
            let w0 = edge_fn(b.x, b.y, c.x, c.y, cx, cy);
            let w1 = edge_fn(c.x, c.y, a.x, a.y, cx, cy);
            let w2 = edge_fn(a.x, a.y, b.x, b.y, cx, cy);
            let inside = (w0 > 0.0 || (w0 == 0.0 && tl0))
                && (w1 > 0.0 || (w1 == 0.0 && tl1))
                && (w2 > 0.0 || (w2 == 0.0 && tl2));
            if !inside {
                continue;
            }
            let z = (w0 * a.z + w1 * b.z + w2 * c.z) * inv_area;
            let zi = z.round() as i32;
            let idx = row + px;
            if zi > i32::from(canvas.depth[idx]) {
                continue;
            }
            if write_depth {
                canvas.depth[idx] = clamp_depth(zi);
            }
            canvas.color[idx] = pack_rgb(blend_overlay(unpack_rgb(canvas.color[idx]), rgb, alpha));
            written += 1;
        }
    }
    written
}

pub(super) fn raster_roof_triangle(
    canvas: &mut Canvas,
    tri: [RoofVertex; 3],
    pattern: &RoofPattern,
    shade: f32,
) -> usize {
    if canvas.width == 0 || canvas.height == 0 || !canvas.has_pixel_storage() {
        return 0;
    }
    let [a, mut b, mut c] = tri;
    if !(a.sx.is_finite()
        && a.sy.is_finite()
        && b.sx.is_finite()
        && b.sy.is_finite()
        && c.sx.is_finite()
        && c.sy.is_finite())
    {
        return 0;
    }
    let mut area = edge_fn(a.sx, a.sy, b.sx, b.sy, c.sx, c.sy);
    if area.abs() < 1e-4 {
        return 0;
    }
    if area < 0.0 {
        std::mem::swap(&mut b, &mut c);
        area = -area;
    }
    let inv_area = 1.0 / area;
    let tl0 = is_top_left_edge(b.sx, b.sy, c.sx, c.sy);
    let tl1 = is_top_left_edge(c.sx, c.sy, a.sx, a.sy);
    let tl2 = is_top_left_edge(a.sx, a.sy, b.sx, b.sy);

    let min_x = (a.sx.min(b.sx).min(c.sx).floor() as i64).clamp(0, canvas.width as i64) as usize;
    let max_x = (a.sx.max(b.sx).max(c.sx).ceil() as i64).clamp(0, canvas.width as i64) as usize;
    let min_y = (a.sy.min(b.sy).min(c.sy).floor() as i64).clamp(0, canvas.height as i64) as usize;
    let max_y = (a.sy.max(b.sy).max(c.sy).ceil() as i64).clamp(0, canvas.height as i64) as usize;
    if min_x >= max_x || min_y >= max_y {
        return 0;
    }

    let width = canvas.width;
    let shade = shade.clamp(0.0, 1.0);
    let mut written = 0usize;
    for py in min_y..max_y {
        let cy = py as f32 + 0.5;
        let row = py * width;
        for px in min_x..max_x {
            let cx = px as f32 + 0.5;
            let w0 = edge_fn(b.sx, b.sy, c.sx, c.sy, cx, cy);
            let w1 = edge_fn(c.sx, c.sy, a.sx, a.sy, cx, cy);
            let w2 = edge_fn(a.sx, a.sy, b.sx, b.sy, cx, cy);
            let inside = (w0 > 0.0 || (w0 == 0.0 && tl0))
                && (w1 > 0.0 || (w1 == 0.0 && tl1))
                && (w2 > 0.0 || (w2 == 0.0 && tl2));
            if !inside {
                continue;
            }
            let z = (w0 * a.z + w1 * b.z + w2 * c.z) * inv_area;
            let zi = z.round() as i32;
            let idx = row + px;
            if zi > i32::from(canvas.depth[idx]) {
                continue;
            }
            let u = (w0 * a.u + w1 * b.u + w2 * c.u) * inv_area;
            let v = (w0 * a.v + w1 * b.v + w2 * c.v) * inv_area;
            let tex = pattern.sample_rgb(u, v);
            let lit = [
                (f32::from(tex[0]) * shade + 0.5).clamp(0.0, 255.0) as u8,
                (f32::from(tex[1]) * shade + 0.5).clamp(0.0, 255.0) as u8,
                (f32::from(tex[2]) * shade + 0.5).clamp(0.0, 255.0) as u8,
            ];
            canvas.color[idx] = pack_rgb(quantize565(lit));
            canvas.depth[idx] = clamp_depth(zi);
            written += 1;
        }
    }
    written
}

pub(super) fn draw_quad_outline(
    canvas: &mut Canvas,
    q: [ScreenVertex; 4],
    rgb: [u8; 3],
    alpha: u8,
) -> usize {
    draw_line_depth(canvas, q[0], q[1], rgb, alpha)
        + draw_line_depth(canvas, q[1], q[2], rgb, alpha)
        + draw_line_depth(canvas, q[2], q[3], rgb, alpha)
        + draw_line_depth(canvas, q[3], q[0], rgb, alpha)
}

fn draw_line_depth(
    canvas: &mut Canvas,
    a: ScreenVertex,
    b: ScreenVertex,
    rgb: [u8; 3],
    alpha: u8,
) -> usize {
    if !(a.x.is_finite() && a.y.is_finite() && b.x.is_finite() && b.y.is_finite()) {
        return 0;
    }
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let steps = dx.abs().max(dy.abs()).ceil().min(4096.0) as i32;
    if steps <= 0 {
        return blend_depth_pixel(
            canvas,
            a.x.round() as i32,
            a.y.round() as i32,
            a.z.round() as i32,
            rgb,
            alpha,
        );
    }
    let inv = 1.0 / steps as f32;
    let mut written = 0usize;
    for i in 0..=steps {
        let t = i as f32 * inv;
        let px = (a.x + dx * t).round() as i32;
        let py = (a.y + dy * t).round() as i32;
        let pz = (a.z + (b.z - a.z) * t).round() as i32;
        written += blend_depth_pixel(canvas, px, py, pz, rgb, alpha);
    }
    written
}

pub(super) fn draw_vertex_brush_marker(
    canvas: &mut Canvas,
    center: ScreenVertex,
    up: bool,
    zoom_level: u32,
    rgb: [u8; 3],
) -> usize {
    let scale = (1 << zoom_level.saturating_sub(1)) as f32;
    let shaft = 8.0 * scale;
    let head = 3.5 * scale;
    let tip_y = if up {
        center.y - shaft
    } else {
        center.y + shaft
    };
    let tip = ScreenVertex {
        x: center.x,
        y: tip_y,
        z: center.z - 8.0,
    };
    let base = ScreenVertex {
        x: center.x,
        y: center.y,
        z: center.z - 8.0,
    };
    let wing_y = if up { tip_y + head } else { tip_y - head };
    let left = ScreenVertex {
        x: center.x - head,
        y: wing_y,
        z: center.z - 8.0,
    };
    let right = ScreenVertex {
        x: center.x + head,
        y: wing_y,
        z: center.z - 8.0,
    };
    // Small diamond around the vertex + vertical elevation arrow.
    let r = 2.5 * scale;
    let d0 = ScreenVertex {
        x: center.x,
        y: center.y - r * 0.5,
        z: center.z - 8.0,
    };
    let d1 = ScreenVertex {
        x: center.x + r,
        y: center.y,
        z: center.z - 8.0,
    };
    let d2 = ScreenVertex {
        x: center.x,
        y: center.y + r * 0.5,
        z: center.z - 8.0,
    };
    let d3 = ScreenVertex {
        x: center.x - r,
        y: center.y,
        z: center.z - 8.0,
    };
    draw_quad_outline(canvas, [d0, d1, d2, d3], rgb, 240)
        + draw_line_depth(canvas, base, tip, rgb, 255)
        + draw_line_depth(canvas, tip, left, rgb, 255)
        + draw_line_depth(canvas, tip, right, rgb, 255)
}

fn blend_depth_pixel(
    canvas: &mut Canvas,
    x: i32,
    y: i32,
    depth: i32,
    rgb: [u8; 3],
    alpha: u8,
) -> usize {
    if !canvas.has_pixel_storage() {
        return 0;
    }
    let (Ok(px), Ok(py)) = (usize::try_from(x), usize::try_from(y)) else {
        return 0;
    };
    if px >= canvas.width || py >= canvas.height {
        return 0;
    }
    let idx = py * canvas.width + px;
    if depth > i32::from(canvas.depth[idx]) {
        return 0;
    }
    canvas.color[idx] = pack_rgb(blend_overlay(unpack_rgb(canvas.color[idx]), rgb, alpha));
    1
}

#[inline]
fn blend_overlay(dst: [u8; 3], src: [u8; 3], alpha: u8) -> [u8; 3] {
    let a = u32::from(alpha);
    let inv = 255 - a;
    quantize565([
        ((u32::from(src[0]) * a + u32::from(dst[0]) * inv + 127) / 255) as u8,
        ((u32::from(src[1]) * a + u32::from(dst[1]) * inv + 127) / 255) as u8,
        ((u32::from(src[2]) * a + u32::from(dst[2]) * inv + 127) / 255) as u8,
    ])
}
