//! Copying 5-6-5 surfaces onto a canvas: blends, crossfades, stretches, pick
//! IDs and status pips.

use super::*;

#[inline(always)]
pub(super) fn widen_565_packed(p: u16) -> u32 {
    pack_rgb(widen_565(p))
}

#[inline(always)]
fn widen_blend5(r5: u8, g5: u8, b5: u8) -> [u8; 3] {
    let g6 = g5 << 1;
    [
        (r5 << 3) | (r5 >> 2),
        (g6 << 2) | (g6 >> 4),
        (b5 << 3) | (b5 >> 2),
    ]
}

#[inline(always)]
fn blend_565_pair(table: &[u8; 32768], row_a5: usize, fg: u16, bg: u16) -> [u8; 3] {
    let sr = usize::from((fg >> 11) & 0x1f);
    let sg = usize::from((fg >> 6) & 0x1f);
    let sb = usize::from(fg & 0x1f);
    let dr = usize::from((bg >> 11) & 0x1f);
    let dg = usize::from((bg >> 6) & 0x1f);
    let db = usize::from(bg & 0x1f);
    widen_blend5(
        table[row_a5 | (sr << 5) | dr],
        table[row_a5 | (sg << 5) | dg],
        table[row_a5 | (sb << 5) | db],
    )
}

#[inline(always)]
fn blend_packed_over_565(table: &[u8; 32768], row_a5: usize, fg: u32, bg: u16) -> [u8; 3] {
    let sr = ((fg >> 19) & 0x1f) as usize;
    let sg = ((fg >> 11) & 0x1f) as usize;
    let sb = ((fg >> 3) & 0x1f) as usize;
    let dr = usize::from((bg >> 11) & 0x1f);
    let dg = usize::from((bg >> 6) & 0x1f);
    let db = usize::from(bg & 0x1f);
    widen_blend5(
        table[row_a5 | (sr << 5) | dr],
        table[row_a5 | (sg << 5) | dg],
        table[row_a5 | (sb << 5) | db],
    )
}

#[inline(always)]
fn blend_565_over_packed(table: &[u8; 32768], row_a5: usize, fg: u16, bg: u32) -> [u8; 3] {
    let sr = usize::from((fg >> 11) & 0x1f);
    let sg = usize::from((fg >> 6) & 0x1f);
    let sb = usize::from(fg & 0x1f);
    let dr = ((bg >> 19) & 0x1f) as usize;
    let dg = ((bg >> 11) & 0x1f) as usize;
    let db = ((bg >> 3) & 0x1f) as usize;
    widen_blend5(
        table[row_a5 | (sr << 5) | dr],
        table[row_a5 | (sg << 5) | dg],
        table[row_a5 | (sb << 5) | db],
    )
}

pub(super) fn blit_surface_to_canvas(
    canvas: &mut Canvas,
    surface: &Surface565,
    at: [i32; 2],
    clip: [i32; 4],
    keyed: bool,
    lot_id: Option<u16>,
) {
    if !surface.is_valid() {
        return;
    }
    let cw = canvas.width as i64;
    let ch = canvas.height as i64;
    let clip_x0 = i64::from(clip[0]).clamp(0, cw);
    let clip_y0 = i64::from(clip[1]).clamp(0, ch);
    let clip_x1 = i64::from(clip[2]).clamp(clip_x0, cw);
    let clip_y1 = i64::from(clip[3]).clamp(clip_y0, ch);

    let ax = i64::from(at[0]);
    let ay = i64::from(at[1]);
    let x0 = ax.clamp(clip_x0, clip_x1);
    let y0 = ay.clamp(clip_y0, clip_y1);
    let x1 = ax.saturating_add(surface.width as i64).clamp(x0, clip_x1);
    let y1 = ay.saturating_add(surface.height as i64).clamp(y0, clip_y1);

    canvas.set_id(lot_id);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let sx0 = (x0 - ax) as usize;
    let span = (x1 - x0) as usize;
    let raw_id = encode_id(lot_id);
    if canvas.has_pixel_storage() {
        let x0_u = x0 as usize;
        let x1_u = x1 as usize;
        for py in y0..y1 {
            let sy = (py - ay) as usize;
            let src_row =
                &surface.pixels[sy * surface.width + sx0..sy * surface.width + sx0 + span];
            let (dst_color, dst_depth, dst_ids) = canvas.row_slices_mut(py as usize, x0_u, x1_u);
            if !keyed {
                for (dst, &pixel) in dst_color.iter_mut().zip(src_row) {
                    *dst = widen_565_packed(pixel);
                }
                dst_depth.fill(0);
                dst_ids.fill(raw_id);
            } else {
                for (i, &pixel) in src_row.iter().enumerate() {
                    if pixel != COLOR_KEY_565 {
                        dst_color[i] = widen_565_packed(pixel);
                        dst_depth[i] = 0;
                        dst_ids[i] = raw_id;
                    }
                }
            }
        }
    } else {
        for py in y0..y1 {
            let sy = (py - ay) as usize;
            let row = &surface.pixels[sy * surface.width..(sy + 1) * surface.width];
            for px in x0..x1 {
                let sx = (px - ax) as usize;
                let pixel = row[sx];
                if keyed && pixel == COLOR_KEY_565 {
                    continue;
                }
                let rgb = widen_565(pixel);
                canvas.plot(px as i32, py as i32, 0, rgb);
            }
        }
    }
}

/// Cross-fades `from` (roof-on `normal`) toward `to` (`roofs_off` or
/// `vacation_badged`) at 8-bit `alpha` (`0..=255`) using the original's 5-6-5
/// blend LUT (`0x6e5eac` via [`crate::canvas::blend565`]) and backdrop substitution when one
/// side is [`COLOR_KEY_565`] (`0x54ef8b..0x54f120`).
pub(super) fn blit_crossfade_to_canvas(
    canvas: &mut Canvas,
    from: &Surface565,
    to: &Surface565,
    at: [i32; 2],
    clip: [i32; 4],
    alpha: u8,
    lot_id: Option<u16>,
) {
    let from_valid = from.is_valid();
    let to_valid = to.is_valid();
    if !from_valid && !to_valid {
        return;
    }
    let a5 = alpha >> 3;
    if a5 == 0 {
        if from_valid {
            if lot_id.is_some() {
                blit_surface_to_canvas(canvas, from, at, clip, true, lot_id);
            } else {
                blit_color_only(canvas, from, at, clip);
            }
        }
        return;
    }
    if a5 >= 31 {
        if to_valid {
            if lot_id.is_some() {
                blit_surface_to_canvas(canvas, to, at, clip, true, lot_id);
            } else {
                blit_color_only(canvas, to, at, clip);
            }
        }
        return;
    }
    let union_w = if from_valid { from.width } else { 0 }.max(if to_valid { to.width } else { 0 });
    let union_h =
        if from_valid { from.height } else { 0 }.max(if to_valid { to.height } else { 0 });

    let cw = canvas.width as i64;
    let ch = canvas.height as i64;
    let clip_x0 = i64::from(clip[0]).clamp(0, cw);
    let clip_y0 = i64::from(clip[1]).clamp(0, ch);
    let clip_x1 = i64::from(clip[2]).clamp(clip_x0, cw);
    let clip_y1 = i64::from(clip[3]).clamp(clip_y0, ch);

    let ax = i64::from(at[0]);
    let ay = i64::from(at[1]);
    let x0 = ax.clamp(clip_x0, clip_x1);
    let y0 = ay.clamp(clip_y0, clip_y1);
    let x1 = ax.saturating_add(union_w as i64).clamp(x0, clip_x1);
    let y1 = ay.saturating_add(union_h as i64).clamp(y0, clip_y1);

    if lot_id.is_some() {
        canvas.set_id(lot_id);
    }
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let table = blend_table();
    let row_a5 = usize::from(a5) << 10;
    let sx0 = (x0 - ax) as usize;
    let span = (x1 - x0) as usize;
    let x0_u = x0 as usize;
    let x1_u = x1 as usize;
    let has_storage = canvas.has_pixel_storage();

    for py in y0..y1 {
        let sy = (py - ay) as usize;
        let from_row = (from_valid && sy < from.height)
            .then(|| &from.pixels[sy * from.width..(sy + 1) * from.width]);
        let to_row =
            (to_valid && sy < to.height).then(|| &to.pixels[sy * to.width..(sy + 1) * to.width]);
        if has_storage {
            let (dst_color, dst_depth, dst_ids) = canvas.row_slices_mut(py as usize, x0_u, x1_u);
            let raw_id = encode_id(lot_id);
            if let (Some(fr), Some(tr)) = (from_row, to_row)
                && sx0 + span <= fr.len()
                && sx0 + span <= tr.len()
            {
                let fr = &fr[sx0..sx0 + span];
                let tr = &tr[sx0..sx0 + span];
                if lot_id.is_some() {
                    for i in 0..span {
                        let p_from = fr[i];
                        let p_to = tr[i];
                        let rgb = match (p_from == COLOR_KEY_565, p_to == COLOR_KEY_565) {
                            (true, true) => continue,
                            (false, false) => blend_565_pair(table, row_a5, p_to, p_from),
                            (false, true) => {
                                blend_packed_over_565(table, row_a5, dst_color[i], p_from)
                            }
                            (true, false) => {
                                blend_565_over_packed(table, row_a5, p_to, dst_color[i])
                            }
                        };
                        dst_color[i] = pack_rgb(rgb);
                        dst_depth[i] = 0;
                        dst_ids[i] = raw_id;
                    }
                } else {
                    for i in 0..span {
                        let p_from = fr[i];
                        let p_to = tr[i];
                        let rgb = match (p_from == COLOR_KEY_565, p_to == COLOR_KEY_565) {
                            (true, true) => continue,
                            (false, false) => blend_565_pair(table, row_a5, p_to, p_from),
                            (false, true) => {
                                blend_packed_over_565(table, row_a5, dst_color[i], p_from)
                            }
                            (true, false) => {
                                blend_565_over_packed(table, row_a5, p_to, dst_color[i])
                            }
                        };
                        dst_color[i] = pack_rgb(rgb);
                    }
                }
                continue;
            }
            for i in 0..span {
                let sx = sx0 + i;
                let p_from = from_row
                    .and_then(|r| r.get(sx).copied())
                    .unwrap_or(COLOR_KEY_565);
                let p_to = to_row
                    .and_then(|r| r.get(sx).copied())
                    .unwrap_or(COLOR_KEY_565);
                let rgb = match (p_from == COLOR_KEY_565, p_to == COLOR_KEY_565) {
                    (true, true) => continue,
                    (false, false) => blend_565_pair(table, row_a5, p_to, p_from),
                    (false, true) => blend_packed_over_565(table, row_a5, dst_color[i], p_from),
                    (true, false) => blend_565_over_packed(table, row_a5, p_to, dst_color[i]),
                };
                dst_color[i] = pack_rgb(rgb);
                if lot_id.is_some() {
                    dst_depth[i] = 0;
                    dst_ids[i] = raw_id;
                }
            }
        } else {
            let canvas_row = py as usize * canvas.width;
            for px in x0..x1 {
                let sx = (px - ax) as usize;
                let p_from = from_row
                    .and_then(|r| r.get(sx).copied())
                    .unwrap_or(COLOR_KEY_565);
                let p_to = to_row
                    .and_then(|r| r.get(sx).copied())
                    .unwrap_or(COLOR_KEY_565);
                let rgb = match (p_from == COLOR_KEY_565, p_to == COLOR_KEY_565) {
                    (true, true) => continue,
                    (false, false) => blend_565_pair(table, row_a5, p_to, p_from),
                    (false, true) => {
                        let bg = canvas.color[canvas_row + px as usize];
                        blend_packed_over_565(table, row_a5, bg, p_from)
                    }
                    (true, false) => {
                        let bg = canvas.color[canvas_row + px as usize];
                        blend_565_over_packed(table, row_a5, p_to, bg)
                    }
                };
                if lot_id.is_some() {
                    canvas.plot(px as i32, py as i32, 0, rgb);
                } else {
                    canvas.plot_color(px as i32, py as i32, rgb);
                }
            }
        }
    }
}

pub(super) fn mark_surface_ids(
    canvas: &mut Canvas,
    surface: &Surface565,
    at: [i32; 2],
    clip: [i32; 4],
    lot_id: u16,
) {
    if !surface.is_valid() {
        return;
    }
    let cw = canvas.width as i64;
    let ch = canvas.height as i64;
    let clip_x0 = i64::from(clip[0]).clamp(0, cw);
    let clip_y0 = i64::from(clip[1]).clamp(0, ch);
    let clip_x1 = i64::from(clip[2]).clamp(clip_x0, cw);
    let clip_y1 = i64::from(clip[3]).clamp(clip_y0, ch);

    let ax = i64::from(at[0]);
    let ay = i64::from(at[1]);
    let x0 = ax.clamp(clip_x0, clip_x1);
    let y0 = ay.clamp(clip_y0, clip_y1);
    let x1 = ax.saturating_add(surface.width as i64).clamp(x0, clip_x1);
    let y1 = ay.saturating_add(surface.height as i64).clamp(y0, clip_y1);

    canvas.set_id(Some(lot_id));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let sx0 = (x0 - ax) as usize;
    let span = (x1 - x0) as usize;
    let raw_id = encode_id(Some(lot_id));
    if canvas.has_pixel_storage() {
        let x0_u = x0 as usize;
        let x1_u = x1 as usize;
        for py in y0..y1 {
            let sy = (py - ay) as usize;
            let src_row =
                &surface.pixels[sy * surface.width + sx0..sy * surface.width + sx0 + span];
            let (_, dst_depth, dst_ids) = canvas.row_slices_mut(py as usize, x0_u, x1_u);
            for (i, &pixel) in src_row.iter().enumerate() {
                if pixel != COLOR_KEY_565 {
                    dst_depth[i] = 0;
                    dst_ids[i] = raw_id;
                }
            }
        }
    } else {
        for py in y0..y1 {
            let sy = (py - ay) as usize;
            let row = &surface.pixels[sy * surface.width..(sy + 1) * surface.width];
            let canvas_row = py as usize * canvas.width;
            for px in x0..x1 {
                let sx = (px - ax) as usize;
                if row[sx] == COLOR_KEY_565 {
                    continue;
                }
                let existing = unpack_rgb(canvas.color[canvas_row + px as usize]);
                canvas.plot(px as i32, py as i32, 0, existing);
            }
        }
    }
}

pub(super) fn blit_surface_stretched_to_canvas(
    canvas: &mut Canvas,
    surface: &Surface565,
    dst_rect: [i32; 2],
    dst_size: [usize; 2],
    clip: [i32; 4],
    keyed: bool,
) {
    let [dw, dh] = dst_size;
    if !surface.is_valid() || surface.width == 0 || surface.height == 0 || dw == 0 || dh == 0 {
        return;
    }
    let cw = canvas.width as i64;
    let ch = canvas.height as i64;
    let clip_x0 = i64::from(clip[0]).clamp(0, cw);
    let clip_y0 = i64::from(clip[1]).clamp(0, ch);
    let clip_x1 = i64::from(clip[2]).clamp(clip_x0, cw);
    let clip_y1 = i64::from(clip[3]).clamp(clip_y0, ch);

    // Match `cRZGraphic::Blt` (`0x5def36..0x5df028`): subtract any destination
    // overhang outside the target surface and clip rect 1:1 from `src` before
    // calling `IDirectDrawSurface::Blt` (`0x605091`) to stretch the remaining
    // source sub-rectangle into the clipped destination rectangle.
    let mut sx0 = 0i64;
    let mut sy0 = 0i64;
    let mut sx1 = surface.width as i64;
    let mut sy1 = surface.height as i64;
    let mut dx0 = i64::from(dst_rect[0]);
    let mut dy0 = i64::from(dst_rect[1]);
    let mut dx1 = dx0.saturating_add(dw as i64);
    let mut dy1 = dy0.saturating_add(dh as i64);

    if dx1 > clip_x1 {
        let over = dx1 - clip_x1;
        sx1 -= over;
        dx1 -= over;
    }
    if dx0 < clip_x0 {
        let over = clip_x0 - dx0;
        sx0 += over;
        dx0 += over;
    }
    if dy1 > clip_y1 {
        let over = dy1 - clip_y1;
        sy1 -= over;
        dy1 -= over;
    }
    if dy0 < clip_y0 {
        let over = clip_y0 - dy0;
        sy0 += over;
        dy0 += over;
    }

    if dx0 >= dx1
        || dy0 >= dy1
        || sx0 >= sx1
        || sy0 >= sy1
        || sx0 < 0
        || sy0 < 0
        || sx1 > surface.width as i64
        || sy1 > surface.height as i64
    {
        return;
    }

    let sw = (sx1 - sx0) as usize;
    let sh = (sy1 - sy0) as usize;
    let out_w = (dx1 - dx0) as usize;
    let out_h = (dy1 - dy0) as usize;
    let src_x0 = sx0 as usize;
    let src_y0 = sy0 as usize;

    if canvas.has_pixel_storage() {
        let x0_u = dx0 as usize;
        let x1_u = dx1 as usize;
        for py in dy0..dy1 {
            let sy = src_y0 + (((py - dy0) as usize) * sh / out_h).min(sh - 1);
            let row = &surface.pixels[sy * surface.width..(sy + 1) * surface.width];
            let dst_color = &mut canvas.color
                [py as usize * canvas.width + x0_u..py as usize * canvas.width + x1_u];
            if !keyed {
                for (i, dst) in dst_color.iter_mut().enumerate() {
                    let sx = src_x0 + (i * sw / out_w).min(sw - 1);
                    *dst = widen_565_packed(row[sx]);
                }
            } else {
                for (i, dst) in dst_color.iter_mut().enumerate() {
                    let sx = src_x0 + (i * sw / out_w).min(sw - 1);
                    let pixel = row[sx];
                    if pixel != COLOR_KEY_565 {
                        *dst = widen_565_packed(pixel);
                    }
                }
            }
        }
    } else {
        for py in dy0..dy1 {
            let sy = src_y0 + (((py - dy0) as usize) * sh / out_h).min(sh - 1);
            let row = &surface.pixels[sy * surface.width..(sy + 1) * surface.width];
            for px in dx0..dx1 {
                let sx = src_x0 + (((px - dx0) as usize) * sw / out_w).min(sw - 1);
                let pixel = row[sx];
                if keyed && pixel == COLOR_KEY_565 {
                    continue;
                }
                canvas.plot_color(px as i32, py as i32, widen_565(pixel));
            }
        }
    }
}

pub(super) fn blit_color_only(
    canvas: &mut Canvas,
    surface: &Surface565,
    at: [i32; 2],
    clip: [i32; 4],
) {
    blit_color_only_mode(canvas, surface, at, clip, true);
}

pub(super) fn blit_color_only_mode(
    canvas: &mut Canvas,
    surface: &Surface565,
    at: [i32; 2],
    clip: [i32; 4],
    keyed: bool,
) {
    if !surface.is_valid() {
        return;
    }
    blit_subrect_to_canvas_mode(
        canvas,
        surface,
        [0, 0, surface.width, surface.height],
        at,
        clip,
        keyed,
    );
}

pub(super) fn blit_subrect_to_canvas(
    canvas: &mut Canvas,
    surface: &Surface565,
    src_rect: [usize; 4],
    at: [i32; 2],
    clip: [i32; 4],
) {
    blit_subrect_to_canvas_mode(canvas, surface, src_rect, at, clip, true);
}

fn blit_subrect_to_canvas_mode(
    canvas: &mut Canvas,
    surface: &Surface565,
    src_rect: [usize; 4],
    at: [i32; 2],
    clip: [i32; 4],
    keyed: bool,
) {
    let [rx, ry, rw, rh] = src_rect;
    if !surface.is_valid()
        || rx.saturating_add(rw) > surface.width
        || ry.saturating_add(rh) > surface.height
    {
        return;
    }
    let cw = canvas.width as i64;
    let ch = canvas.height as i64;
    let clip_x0 = i64::from(clip[0]).clamp(0, cw);
    let clip_y0 = i64::from(clip[1]).clamp(0, ch);
    let clip_x1 = i64::from(clip[2]).clamp(clip_x0, cw);
    let clip_y1 = i64::from(clip[3]).clamp(clip_y0, ch);

    let ax = i64::from(at[0]);
    let ay = i64::from(at[1]);
    let x0 = ax.clamp(clip_x0, clip_x1);
    let y0 = ay.clamp(clip_y0, clip_y1);
    let x1 = ax.saturating_add(rw as i64).clamp(x0, clip_x1);
    let y1 = ay.saturating_add(rh as i64).clamp(y0, clip_y1);

    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let sx0 = rx + (x0 - ax) as usize;
    let span = (x1 - x0) as usize;
    if canvas.has_pixel_storage() {
        let x0_u = x0 as usize;
        let x1_u = x1 as usize;
        for py in y0..y1 {
            let sy = ry + (py - ay) as usize;
            let src_row =
                &surface.pixels[sy * surface.width + sx0..sy * surface.width + sx0 + span];
            let dst_color = &mut canvas.color
                [py as usize * canvas.width + x0_u..py as usize * canvas.width + x1_u];
            if !keyed {
                for (dst, &pixel) in dst_color.iter_mut().zip(src_row) {
                    *dst = widen_565_packed(pixel);
                }
            } else {
                for (dst, &pixel) in dst_color.iter_mut().zip(src_row) {
                    if pixel != COLOR_KEY_565 {
                        *dst = widen_565_packed(pixel);
                    }
                }
            }
        }
    } else {
        for py in y0..y1 {
            let sy = ry + (py - ay) as usize;
            let row = &surface.pixels[sy * surface.width..(sy + 1) * surface.width];
            for px in x0..x1 {
                let sx = rx + (px - ax) as usize;
                let pixel = row[sx];
                if keyed && pixel == COLOR_KEY_565 {
                    continue;
                }
                canvas.plot_color(px as i32, py as i32, widen_565(pixel));
            }
        }
    }
}

pub(super) fn draw_status_pip(canvas: &mut Canvas, center: [i32; 2], clip: [i32; 4], rgb: [u8; 3]) {
    let fill = quantize565(rgb);
    let border = [0x18, 0x18, 0x18];
    for dy in -3..=3 {
        let py = center[1].saturating_add(dy);
        if py < clip[1] || py >= clip[3] {
            continue;
        }
        for dx in -3..=3 {
            let dist2 = dx * dx + dy * dy;
            if dist2 > 9 {
                continue;
            }
            let px = center[0].saturating_add(dx);
            if px < clip[0] || px >= clip[2] {
                continue;
            }
            canvas.plot_color(px, py, if dist2 >= 5 { border } else { fill });
        }
    }
}
