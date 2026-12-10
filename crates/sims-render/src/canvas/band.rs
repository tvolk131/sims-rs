//! Drawing into one row band of a canvas: plotting, grass, row blits and water.

use super::*;

impl CanvasBand<'_> {
    /// Clamps a clipped column span `[x0, x1)` to this band's column window
    /// `[x_lo, x_hi)` ([`Canvas::split_bands_in`]). Every blitter derives its
    /// source column from the clamped `x0`, so pixels inside the window are
    /// drawn exactly as without one.
    #[inline(always)]
    pub(crate) fn window_x(&self, x0: usize, x1: usize) -> (usize, usize) {
        (x0.max(self.x_lo), x1.min(self.x_hi))
    }

    /// Whether column `px` lies inside this band's column window.
    #[inline(always)]
    pub(crate) fn in_window(&self, px: usize) -> bool {
        px >= self.x_lo && px < self.x_hi
    }

    #[inline]
    pub(crate) fn plot_color(&mut self, x: i32, y: i32, rgb: [u8; 3]) {
        let (Ok(px), Ok(py)) = (usize::try_from(x), usize::try_from(y)) else {
            return;
        };
        if self.in_window(px) && py >= self.y0 && py < self.y1 {
            self.color[(py - self.y0) * self.width + px] = pack_rgb(rgb);
        }
    }

    /// Legacy `SPR#` color-only blitter (`0x4c27c6`) for DGRP parts backed by
    /// `SPR#` without a depth companion: writes shaded/palette-mapped color and
    /// `pen` pick ID while neither testing nor modifying `self.depth`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn blit_legacy_color_sprite(
        &mut self,
        image: &Image,
        at: [i32; 2],
        flip: bool,
        pen: Option<u16>,
        map_rgb: impl Fn([u8; 3]) -> [u8; 3],
    ) {
        let Some((x0, x1, ax, left_skip, _, _)) = clip_x(at[0], image.width, self.width, None)
        else {
            return;
        };
        let (mut y0, mut y1, ay) = clip_span(at[1], image.height, self.height);
        y0 = y0.max(self.y0);
        y1 = y1.min(self.y1);
        let (x0, x1) = self.window_x(x0, x1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let img_w = image.width;
        let rgba = image.rgba.as_chunks::<4>().0;
        let pen = encode_id(pen);
        let ix_base = (x0 as i64 - ax) as usize + left_skip;
        for py in y0..y1 {
            let sy = (py as i64 - ay) as usize;
            let src_row = sy * img_w;
            let dst_row = (py - self.y0) * self.width;
            for x in x0..x1 {
                let col = ix_base + (x - x0);
                let sx = if flip { img_w - 1 - col } else { col };
                let px = rgba[src_row + sx];
                if px[3] == 0 {
                    continue;
                }
                let idx = dst_row + x;
                self.color[idx] = pack_rgb(map_rgb([px[0], px[1], px[2]]));
                self.ids[idx] = pen;
            }
        }
    }

    /// One wall pixel, against the depth as the wall blits test it.
    pub(crate) fn plot_wall_pixel(&mut self, x: i32, y: i32, depth: i32, rgb: [u8; 3]) {
        let (Ok(px), Ok(py)) = (usize::try_from(x), usize::try_from(y)) else {
            return;
        };
        if self.in_window(px) && py >= self.y0 && py < self.y1 {
            let i = (py - self.y0) * self.width + px;
            if depth <= i32::from(self.depth[i]) + 1 {
                self.depth[i] = clamp_depth(depth);
                self.ids[i] = ID_NONE;
                self.color[i] = pack_rgb(rgb);
            }
        }
    }

    #[inline]
    pub(crate) fn plot_grass_span(
        &mut self,
        x: i32,
        y: i32,
        depth: i32,
        depth_clamped: u16,
        pixels: [u32; 4],
    ) {
        if depth > i32::from(u16::MAX) {
            return;
        }
        let Ok(py) = usize::try_from(y) else {
            return;
        };
        if py < self.y0 || py >= self.y1 {
            return;
        }
        let local_row = (py - self.y0) * self.width;
        if usize::try_from(x).is_ok_and(|x| x >= self.x_lo && x.saturating_add(4) <= self.x_hi) {
            let start = local_row + x as usize;
            let end = start + 4;
            // Native `0x49da21` (`0x49daa4..0x49dabe`) writes grass columns
            // unconditionally (no depth test) in back-to-front diagonal tile
            // order (`0x4ad4bd` -> `0x4aee4c`).
            self.depth[start..end].fill(depth_clamped);
            self.color[start..end].copy_from_slice(&pixels);
            self.ids[start..end].fill(ID_NONE);
            return;
        }
        for (i, &packed) in pixels.iter().enumerate() {
            let Some(px) = x
                .checked_add(i as i32)
                .and_then(|v| usize::try_from(v).ok())
            else {
                continue;
            };
            if self.in_window(px) {
                let target = local_row + px;
                self.depth[target] = depth_clamped;
                self.ids[target] = ID_NONE;
                self.color[target] = packed;
            }
        }
    }

    #[inline]
    pub(crate) fn plot_grass_blade(
        &mut self,
        x: i32,
        top: i32,
        bottom: i32,
        depth: i32,
        depth_clamped: u16,
        packed: u32,
    ) {
        if depth > i32::from(u16::MAX) || top > bottom || self.y0 >= self.y1 {
            return;
        }
        let Ok(px) = usize::try_from(x) else {
            return;
        };
        if !self.in_window(px) {
            return;
        }
        let Ok(bottom_usize) = usize::try_from(bottom) else {
            return;
        };
        let y0 = (top.max(0) as usize).max(self.y0);
        let y1 = bottom_usize.min(self.y1 - 1);
        if y0 > y1 {
            return;
        }
        let width = self.width;
        // Native `0x49d902` (`0x49d99b..0x49d9b3`, `0x49da00..0x49da13`)
        // writes grass blades unconditionally (no depth test).
        for py in y0..=y1 {
            let idx = (py - self.y0) * width + px;
            self.depth[idx] = depth_clamped;
            self.ids[idx] = ID_NONE;
            self.color[idx] = packed;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn blit_row_depth_flat(
        &mut self,
        image: &Image,
        spans: &RowSpans,
        at: [i32; 2],
        light: Light,
        columns: Option<[i32; 2]>,
        sub_rect: Option<[usize; 4]>,
        clip_bottom: Option<i32>,
        pen: Option<u16>,
        row_depth: impl Fn(i32) -> i32,
    ) {
        let Some((mut x0, mut x1, ax, left_skip, _, _)) =
            clip_x(at[0], image.width, self.width, columns)
        else {
            return;
        };
        let max_h = match clip_bottom {
            Some(cb) => self.height.min(cb.max(0) as usize),
            None => self.height,
        };
        let (mut y0, mut y1, ay) = clip_span(at[1], image.height, max_h);
        if let Some([ix0, iy0, ix1, iy1]) = sub_rect {
            if ix0 >= ix1 || iy0 >= iy1 {
                return;
            }
            let wide = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
            let base_x = i64::from(at[0]);
            let lim_x = wide(self.width);
            let lim_y = wide(max_h);
            x0 = x0.max(base_x.saturating_add(wide(ix0)).clamp(0, lim_x) as usize);
            x1 = x1.min(base_x.saturating_add(wide(ix1)).clamp(0, lim_x) as usize);
            y0 = y0.max(ay.saturating_add(wide(iy0)).clamp(0, lim_y) as usize);
            y1 = y1.min(ay.saturating_add(wide(iy1)).clamp(0, lim_y) as usize);
        }
        y0 = y0.max(self.y0);
        y1 = y1.min(self.y1);
        let (x0, x1) = self.window_x(x0, x1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let width = self.width;
        let img_w = image.width;
        let rgba = image.rgba.as_chunks::<4>().0;
        let table = blend_table();
        let pen = encode_id(pen);
        let ix_min = (x0 as i64 - ax) as usize + left_skip;
        let ix_max = ix_min + (x1 - x0);
        match light.level() {
            None => {
                for py in y0..y1 {
                    let iy = (py as i64 - ay) as usize;
                    let row_spans = spans.row(iy);
                    if row_spans.is_empty() {
                        continue;
                    }
                    let d = row_depth(py as i32);
                    let d_clamped = clamp_depth(d);
                    let src_row = iy * img_w;
                    let dst_base = (py - self.y0) * width + x0;
                    for span in row_spans {
                        let s = (span.start as usize).max(ix_min);
                        let e = (span.end as usize).min(ix_max);
                        if s >= e {
                            continue;
                        }
                        let dst_off = dst_base + (s - ix_min);
                        let len = e - s;
                        let src_px = &rgba[src_row + s..src_row + e];
                        let dc = &mut self.color[dst_off..dst_off + len];
                        let dd = &mut self.depth[dst_off..dst_off + len];
                        let di = &mut self.ids[dst_off..dst_off + len];
                        if span.all_opaque {
                            for i in 0..len {
                                if d <= i32::from(dd[i]) {
                                    let px = src_px[i];
                                    dd[i] = d_clamped;
                                    di[i] = pen;
                                    dc[i] = pack_rgb([px[0], px[1], px[2]]);
                                }
                            }
                        } else {
                            for i in 0..len {
                                let px = src_px[i];
                                let a = px[3];
                                if a < FAINT || d > i32::from(dd[i]) {
                                    continue;
                                }
                                dd[i] = d_clamped;
                                di[i] = pen;
                                let rgb = [px[0], px[1], px[2]];
                                if a == 255 {
                                    dc[i] = pack_rgb(rgb);
                                } else {
                                    dc[i] = blend565_packed(table, rgb, dc[i], a);
                                }
                            }
                        }
                    }
                }
            }
            Some(l) => {
                let lt = light::tables();
                let (tr, tg, tb) = (&lt.r[l], &lt.g[l], &lt.b[l]);
                for py in y0..y1 {
                    let iy = (py as i64 - ay) as usize;
                    let row_spans = spans.row(iy);
                    if row_spans.is_empty() {
                        continue;
                    }
                    let d = row_depth(py as i32);
                    let d_clamped = clamp_depth(d);
                    let src_row = iy * img_w;
                    let dst_base = (py - self.y0) * width + x0;
                    for span in row_spans {
                        let s = (span.start as usize).max(ix_min);
                        let e = (span.end as usize).min(ix_max);
                        if s >= e {
                            continue;
                        }
                        let dst_off = dst_base + (s - ix_min);
                        let len = e - s;
                        let src_px = &rgba[src_row + s..src_row + e];
                        let dc = &mut self.color[dst_off..dst_off + len];
                        let dd = &mut self.depth[dst_off..dst_off + len];
                        let di = &mut self.ids[dst_off..dst_off + len];
                        if span.all_opaque {
                            for i in 0..len {
                                if d <= i32::from(dd[i]) {
                                    let px = src_px[i];
                                    dd[i] = d_clamped;
                                    di[i] = pen;
                                    dc[i] = pack_rgb([
                                        tr[usize::from(px[0] >> 3)],
                                        tg[usize::from(px[1] >> 2)],
                                        tb[usize::from(px[2] >> 3)],
                                    ]);
                                }
                            }
                        } else {
                            for i in 0..len {
                                let px = src_px[i];
                                let a = px[3];
                                if a < FAINT || d > i32::from(dd[i]) {
                                    continue;
                                }
                                dd[i] = d_clamped;
                                di[i] = pen;
                                let rgb = [
                                    tr[usize::from(px[0] >> 3)],
                                    tg[usize::from(px[1] >> 2)],
                                    tb[usize::from(px[2] >> 3)],
                                ];
                                if a == 255 {
                                    dc[i] = pack_rgb(rgb);
                                } else {
                                    dc[i] = blend565_packed(table, rgb, dc[i], a);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn blit_row_depth_shaded(
        &mut self,
        image: &Image,
        spans: &RowSpans,
        at: [i32; 2],
        light: impl Fn(usize, usize) -> Light,
        columns: Option<[i32; 2]>,
        sub_rect: Option<[usize; 4]>,
        clip_bottom: Option<i32>,
        pen: Option<u16>,
        row_depth: impl Fn(i32) -> i32,
    ) {
        let Some((mut x0, mut x1, ax, left_skip, _, _)) =
            clip_x(at[0], image.width, self.width, columns)
        else {
            return;
        };
        let max_h = match clip_bottom {
            Some(cb) => self.height.min(cb.max(0) as usize),
            None => self.height,
        };
        let (mut y0, mut y1, ay) = clip_span(at[1], image.height, max_h);
        if let Some([ix0, iy0, ix1, iy1]) = sub_rect {
            if ix0 >= ix1 || iy0 >= iy1 {
                return;
            }
            let wide = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
            let base_x = i64::from(at[0]);
            let lim_x = wide(self.width);
            let lim_y = wide(max_h);
            x0 = x0.max(base_x.saturating_add(wide(ix0)).clamp(0, lim_x) as usize);
            x1 = x1.min(base_x.saturating_add(wide(ix1)).clamp(0, lim_x) as usize);
            y0 = y0.max(ay.saturating_add(wide(iy0)).clamp(0, lim_y) as usize);
            y1 = y1.min(ay.saturating_add(wide(iy1)).clamp(0, lim_y) as usize);
        }
        y0 = y0.max(self.y0);
        y1 = y1.min(self.y1);
        let (x0, x1) = self.window_x(x0, x1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let width = self.width;
        let img_w = image.width;
        let rgba = image.rgba.as_chunks::<4>().0;
        let table = blend_table();
        let lt = light::tables();
        let pen = encode_id(pen);
        let ix_min = (x0 as i64 - ax) as usize + left_skip;
        let ix_max = ix_min + (x1 - x0);
        for py in y0..y1 {
            let iy = (py as i64 - ay) as usize;
            let row_spans = spans.row(iy);
            if row_spans.is_empty() {
                continue;
            }
            let d = row_depth(py as i32);
            let d_clamped = clamp_depth(d);
            let src_row = iy * img_w;
            let dst_base = (py - self.y0) * width + x0;
            for span in row_spans {
                let s = (span.start as usize).max(ix_min);
                let e = (span.end as usize).min(ix_max);
                if s >= e {
                    continue;
                }
                let dst_off = dst_base + (s - ix_min);
                let len = e - s;
                let src_px = &rgba[src_row + s..src_row + e];
                let dc = &mut self.color[dst_off..dst_off + len];
                let dd = &mut self.depth[dst_off..dst_off + len];
                let di = &mut self.ids[dst_off..dst_off + len];
                if span.all_opaque {
                    for i in 0..len {
                        if d <= i32::from(dd[i]) {
                            let px = src_px[i];
                            dd[i] = d_clamped;
                            di[i] = pen;
                            dc[i] =
                                pack_rgb(light(s + i, iy).apply_with(lt, [px[0], px[1], px[2]]));
                        }
                    }
                } else {
                    for i in 0..len {
                        let px = src_px[i];
                        let a = px[3];
                        if a < FAINT || d > i32::from(dd[i]) {
                            continue;
                        }
                        dd[i] = d_clamped;
                        di[i] = pen;
                        let rgb = light(s + i, iy).apply_with(lt, [px[0], px[1], px[2]]);
                        if a == 255 {
                            dc[i] = pack_rgb(rgb);
                        } else {
                            dc[i] = blend565_packed(table, rgb, dc[i], a);
                        }
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_water_overlay(
        &mut self,
        image: &Image,
        spans: &RowSpans,
        at: [i32; 2],
        clip_bottom: i32,
        light: Light,
        pen: Option<u16>,
        row_depth: impl Fn(i32) -> i32,
    ) {
        let max_h = self.height.min(clip_bottom.max(0) as usize);
        let (x0, x1, ax) = clip_span(at[0], image.width, self.width);
        let (mut y0, mut y1, ay) = clip_span(at[1], image.height, max_h);
        y0 = y0.max(self.y0);
        y1 = y1.min(self.y1);
        let (x0, x1) = self.window_x(x0, x1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let table = blend_table();
        let lt = light::tables();
        let pen = encode_id(pen);
        let width = self.width;
        let img_w = image.width;
        let rgba = image.rgba.as_chunks::<4>().0;
        let ix_min = (x0 as i64 - ax) as usize;
        let ix_max = ix_min + (x1 - x0);
        let light_rows = light.level().map(|l| (&lt.r[l], &lt.g[l], &lt.b[l]));
        for py in y0..y1 {
            let iy = (py as i64 - ay) as usize;
            let row_spans = spans.row(iy);
            if row_spans.is_empty() {
                continue;
            }
            let d = clamp_depth(row_depth(py as i32));
            let src_row = iy * img_w;
            let dst_base = (py - self.y0) * width + x0;
            for span in row_spans {
                let s = (span.start as usize).max(ix_min);
                let e = (span.end as usize).min(ix_max);
                if s >= e {
                    continue;
                }
                let dst_off = dst_base + (s - ix_min);
                let len = e - s;
                let src_px = &rgba[src_row + s..src_row + e];
                let dc = &mut self.color[dst_off..dst_off + len];
                let dd = &mut self.depth[dst_off..dst_off + len];
                let di = &mut self.ids[dst_off..dst_off + len];
                for i in 0..len {
                    let px = src_px[i];
                    let a = px[3];
                    let a5 = a >> 3;
                    if a5 == 0 {
                        continue;
                    }
                    dd[i] = d;
                    di[i] = pen;
                    let rgb = match light_rows {
                        None => [px[0], px[1], px[2]],
                        Some((tr, tg, tb)) => [
                            tr[usize::from(px[0] >> 3)],
                            tg[usize::from(px[1] >> 2)],
                            tb[usize::from(px[2] >> 3)],
                        ],
                    };
                    if a5 >= 31 {
                        dc[i] = pack_rgb(rgb);
                    } else {
                        dc[i] = blend565_packed(table, rgb, dc[i], a);
                    }
                }
            }
        }
    }
}
