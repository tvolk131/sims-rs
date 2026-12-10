//! Drawing masked walls, depth sprites and shade masks into a row band, and
//! the SIMD fast paths for opaque sprite spans.

use super::*;

impl CanvasBand<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_wall_masked_flat(
        &mut self,
        pattern: &Image,
        pat_spans: &RowSpans,
        mask: &Image,
        mask_spans: &RowSpans,
        at: [i32; 2],
        columns: Option<[i32; 2]>,
        light: Light,
        pen: Option<u16>,
        depth_table: &Depth,
        wall_depth: WallDepth,
    ) {
        let Some((x0, x1, ax, left_skip, _, _)) = clip_x(at[0], pattern.width, self.width, columns)
        else {
            return;
        };
        let (mut y0, mut y1, ay) = clip_span(at[1], pattern.height, self.height);
        y0 = y0.max(self.y0);
        y1 = y1.min(self.y1);
        let (x0, x1) = self.window_x(x0, x1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let width = self.width;
        let pat_w = pattern.width;
        let mask_w = mask.width;
        let pat_px = pattern.rgba.as_chunks::<4>().0;
        let mask_px = mask.rgba.as_chunks::<4>().0;
        let table = blend_table();
        let lt = light::tables();
        let pen = encode_id(pen);
        let light_rows = light.level().map(|l| (&lt.r[l], &lt.g[l], &lt.b[l]));
        let ix_min = (x0 as i64 - ax) as usize + left_skip;
        let ix_max = ix_min + (x1 - x0);
        let depth_cols = depth_table.columns();
        for py in y0..y1 {
            let sy = py as i32;
            let iy = (py as i64 - ay) as usize;
            let Some((ps, pe)) = pat_spans.row_bounds(iy) else {
                continue;
            };
            let p_lo = ps.max(ix_min);
            let p_hi = pe.min(ix_max);
            if p_lo >= p_hi {
                continue;
            }
            // Hoist row-constant `Depth::stand(anchor, sy)` out of the X loop.
            let stand_y = match wall_depth {
                WallDepth::Straight { anchor, .. } => depth_table.stand(anchor, sy),
                WallDepth::Diagonal { anchor, edge_on } => {
                    depth_table.diagonal(anchor, sy, edge_on)
                }
            };
            let pat_row = iy * pat_w;
            let mask_row = iy * mask_w;
            let dst_base = (py - self.y0) * width + x0;
            for span in mask_spans.row(iy) {
                let s = (span.start as usize).max(p_lo);
                let e = (span.end as usize).min(p_hi);
                if s >= e {
                    continue;
                }
                let dst_off = dst_base + (s - ix_min);
                let len = e - s;
                let px_start = (x0 + (s - ix_min)) as i32;
                let pat_slice = &pat_px[pat_row + s..pat_row + e];
                let dc = &mut self.color[dst_off..dst_off + len];
                let dd = &mut self.depth[dst_off..dst_off + len];
                let di = &mut self.ids[dst_off..dst_off + len];
                // When straight-wall column indices lie strictly within `depth_cols`,
                // slice them once to eliminate per-pixel clamping in the inner loop.
                let col_slice: Option<&[i32]> = match wall_depth {
                    WallDepth::Straight {
                        first, sprite_left, ..
                    } => {
                        let start_idx =
                            i64::from(first) + (i64::from(px_start) - i64::from(sprite_left));
                        let end_idx = start_idx + len as i64;
                        if start_idx >= 0 && end_idx <= depth_cols.len() as i64 {
                            Some(&depth_cols[start_idx as usize..end_idx as usize])
                        } else {
                            None
                        }
                    }
                    WallDepth::Diagonal { .. } => None,
                };
                if span.all_opaque {
                    // ma == 255 for every pixel in this span => (pa * 255) / 255 == pa.
                    for i in 0..len {
                        let p = pat_slice[i];
                        let a = p[3];
                        if a < FAINT {
                            continue;
                        }
                        let d = match wall_depth {
                            WallDepth::Straight {
                                first, sprite_left, ..
                            } => match col_slice {
                                Some(cs) => stand_y.saturating_add(cs[i]),
                                None => depth_table.wall_with_stand(
                                    stand_y,
                                    first,
                                    (px_start + i as i32).saturating_sub(sprite_left),
                                ),
                            },
                            WallDepth::Diagonal { .. } => stand_y,
                        };
                        if d > i32::from(dd[i]) + 1 {
                            continue;
                        }
                        let rgb = match light_rows {
                            None => [p[0], p[1], p[2]],
                            Some((tr, tg, tb)) => [
                                tr[usize::from(p[0] >> 3)],
                                tg[usize::from(p[1] >> 2)],
                                tb[usize::from(p[2] >> 3)],
                            ],
                        };
                        dd[i] = clamp_depth(d);
                        di[i] = pen;
                        if a == 255 {
                            dc[i] = pack_rgb(rgb);
                        } else {
                            dc[i] = blend565_packed(table, rgb, dc[i], a);
                        }
                    }
                } else {
                    let mask_slice = &mask_px[mask_row + s..mask_row + e];
                    for i in 0..len {
                        let p = pat_slice[i];
                        let pa = p[3];
                        if pa < FAINT {
                            continue;
                        }
                        let ma = mask_slice[i][3];
                        let a = ((u16::from(pa) * u16::from(ma)) / 255) as u8;
                        if a < FAINT {
                            continue;
                        }
                        let d = match wall_depth {
                            WallDepth::Straight {
                                first, sprite_left, ..
                            } => match col_slice {
                                Some(cs) => stand_y.saturating_add(cs[i]),
                                None => depth_table.wall_with_stand(
                                    stand_y,
                                    first,
                                    (px_start + i as i32).saturating_sub(sprite_left),
                                ),
                            },
                            WallDepth::Diagonal { .. } => stand_y,
                        };
                        if d > i32::from(dd[i]) + 1 {
                            continue;
                        }
                        let rgb = match light_rows {
                            None => [p[0], p[1], p[2]],
                            Some((tr, tg, tb)) => [
                                tr[usize::from(p[0] >> 3)],
                                tg[usize::from(p[1] >> 2)],
                                tb[usize::from(p[2] >> 3)],
                            ],
                        };
                        dd[i] = clamp_depth(d);
                        di[i] = pen;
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
    pub(crate) fn draw_wall_masked_shaded(
        &mut self,
        pattern: &Image,
        pat_spans: &RowSpans,
        mask: &Image,
        mask_spans: &RowSpans,
        at: [i32; 2],
        columns: Option<[i32; 2]>,
        light: impl Fn(usize, usize) -> Light,
        pen: Option<u16>,
        depth_table: &Depth,
        wall_depth: WallDepth,
    ) {
        let Some((x0, x1, ax, left_skip, _, _)) = clip_x(at[0], pattern.width, self.width, columns)
        else {
            return;
        };
        let (mut y0, mut y1, ay) = clip_span(at[1], pattern.height, self.height);
        y0 = y0.max(self.y0);
        y1 = y1.min(self.y1);
        let (x0, x1) = self.window_x(x0, x1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let width = self.width;
        let pat_w = pattern.width;
        let mask_w = mask.width;
        let pat_px = pattern.rgba.as_chunks::<4>().0;
        let mask_px = mask.rgba.as_chunks::<4>().0;
        let table = blend_table();
        let lt = light::tables();
        let pen = encode_id(pen);
        let ix_min = (x0 as i64 - ax) as usize + left_skip;
        let ix_max = ix_min + (x1 - x0);
        let depth_cols = depth_table.columns();
        for py in y0..y1 {
            let sy = py as i32;
            let iy = (py as i64 - ay) as usize;
            let Some((ps, pe)) = pat_spans.row_bounds(iy) else {
                continue;
            };
            let p_lo = ps.max(ix_min);
            let p_hi = pe.min(ix_max);
            if p_lo >= p_hi {
                continue;
            }
            let stand_y = match wall_depth {
                WallDepth::Straight { anchor, .. } => depth_table.stand(anchor, sy),
                WallDepth::Diagonal { anchor, edge_on } => {
                    depth_table.diagonal(anchor, sy, edge_on)
                }
            };
            let pat_row = iy * pat_w;
            let mask_row = iy * mask_w;
            let dst_base = (py - self.y0) * width + x0;
            for span in mask_spans.row(iy) {
                let s = (span.start as usize).max(p_lo);
                let e = (span.end as usize).min(p_hi);
                if s >= e {
                    continue;
                }
                let dst_off = dst_base + (s - ix_min);
                let len = e - s;
                let px_start = (x0 + (s - ix_min)) as i32;
                let pat_slice = &pat_px[pat_row + s..pat_row + e];
                let mask_slice = &mask_px[mask_row + s..mask_row + e];
                let dc = &mut self.color[dst_off..dst_off + len];
                let dd = &mut self.depth[dst_off..dst_off + len];
                let di = &mut self.ids[dst_off..dst_off + len];
                let col_slice: Option<&[i32]> = match wall_depth {
                    WallDepth::Straight {
                        first, sprite_left, ..
                    } => {
                        let start_idx =
                            i64::from(first) + (i64::from(px_start) - i64::from(sprite_left));
                        let end_idx = start_idx + len as i64;
                        if start_idx >= 0 && end_idx <= depth_cols.len() as i64 {
                            Some(&depth_cols[start_idx as usize..end_idx as usize])
                        } else {
                            None
                        }
                    }
                    WallDepth::Diagonal { .. } => None,
                };
                for i in 0..len {
                    let p = pat_slice[i];
                    let pa = p[3];
                    if pa < FAINT {
                        continue;
                    }
                    let a = if span.all_opaque {
                        pa
                    } else {
                        ((u16::from(pa) * u16::from(mask_slice[i][3])) / 255) as u8
                    };
                    if a < FAINT {
                        continue;
                    }
                    let d = match wall_depth {
                        WallDepth::Straight {
                            first, sprite_left, ..
                        } => match col_slice {
                            Some(cs) => stand_y.saturating_add(cs[i]),
                            None => depth_table.wall_with_stand(
                                stand_y,
                                first,
                                (px_start + i as i32).saturating_sub(sprite_left),
                            ),
                        },
                        WallDepth::Diagonal { .. } => stand_y,
                    };
                    if d > i32::from(dd[i]) + 1 {
                        continue;
                    }
                    let rgb = light(s + i, iy).apply_with(lt, [p[0], p[1], p[2]]);
                    dd[i] = clamp_depth(d);
                    di[i] = pen;
                    if a == 255 {
                        dc[i] = pack_rgb(rgb);
                    } else {
                        dc[i] = blend565_packed(table, rgb, dc[i], a);
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn blit_depth_sprite_flat(
        &mut self,
        image: &Image,
        spans: &RowSpans,
        at: [i32; 2],
        flip: bool,
        light: Light,
        slack: i32,
        columns: Option<[i32; 2]>,
        pen: Option<u16>,
        depth_table: &Depth,
        sprite_depth: SpriteDepth,
    ) {
        let Some((x0, x1, ax, left_skip, _, _)) = clip_x(at[0], image.width, self.width, columns)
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
        let depth_bytes = image.depth.as_deref();
        if matches!(sprite_depth, SpriteDepth::Sprite(_)) && depth_bytes.is_none() {
            // Byte defaults to 255, which `Depth::sprite` never draws.
            return;
        }
        let width = self.width;
        let img_w = image.width;
        let rgba = image.rgba.as_chunks::<4>().0;
        let table = blend_table();
        let lt = light::tables();
        let pen = encode_id(pen);
        let light_rows = light.level().map(|l| (&lt.r[l], &lt.g[l], &lt.b[l]));
        let ix_base = (x0 as i64 - ax) as usize + left_skip;
        let ix_end = ix_base + (x1 - x0);
        let sprite_bytes = depth_table.sprite_bytes();
        for py in y0..y1 {
            let sy = py as i32;
            let iy = (py as i64 - ay) as usize;
            let row_spans = spans.row(iy);
            if row_spans.is_empty() {
                continue;
            }
            let trim_stand_y = match sprite_depth {
                SpriteDepth::Trim { anchor, .. } => depth_table.stand(anchor, sy),
                _ => 0,
            };
            let src_row = iy * img_w;
            let dst_base = (py - self.y0) * width + x0;
            if !flip {
                for span in row_spans {
                    let s = (span.start as usize).max(ix_base);
                    let e = (span.end as usize).min(ix_end);
                    if s >= e {
                        continue;
                    }
                    let dst_off = dst_base + (s - ix_base);
                    let px_start = (x0 + (s - ix_base)) as i32;
                    let len = e - s;
                    let src_px = &rgba[src_row + s..src_row + e];
                    let dc = &mut self.color[dst_off..dst_off + len];
                    let dd = &mut self.depth[dst_off..dst_off + len];
                    let di = &mut self.ids[dst_off..dst_off + len];
                    let mut cd = self
                        .censor_depth
                        .as_deref_mut()
                        .map(|m| &mut m[dst_off..dst_off + len]);
                    if span.all_opaque {
                        match light_rows {
                            None => match sprite_depth {
                                SpriteDepth::Flat(d) if cd.is_none() => {
                                    blit_opaque_flat_depth_unlit(src_px, dc, dd, di, d, slack, pen);
                                }
                                SpriteDepth::Flat(d) => {
                                    let d_clamped = clamp_depth(d);
                                    for i in 0..len {
                                        if d > i32::from(dd[i]).saturating_add(slack) {
                                            continue;
                                        }
                                        if let Some(c) = cd.as_deref_mut()
                                            && d <= i32::from(c[i]).saturating_add(slack)
                                        {
                                            c[i] = d_clamped;
                                        }
                                        dd[i] = d_clamped;
                                        di[i] = pen;
                                        dc[i] = pack_rgba_le(src_px[i]);
                                    }
                                }
                                SpriteDepth::Sprite(anchor) => {
                                    if cd.is_none()
                                        && let Some(db) = depth_bytes
                                        && src_row + e <= db.len()
                                        && let Ok(bytes_arr) = <&[i32; 255]>::try_from(sprite_bytes)
                                        && (0..=1024).contains(&slack)
                                    {
                                        blit_opaque_sprite_depth_unlit(
                                            src_px,
                                            &db[src_row + s..src_row + e],
                                            dc,
                                            dd,
                                            di,
                                            anchor.depth,
                                            slack,
                                            pen,
                                            bytes_arr,
                                        );
                                    } else {
                                        for i in 0..len {
                                            let byte = depth_bytes.map_or(255, |db| {
                                                db.get(src_row + s + i).copied().unwrap_or(255)
                                            });
                                            let Some(d) = depth_table.sprite(anchor, byte) else {
                                                continue;
                                            };
                                            if d > i32::from(dd[i]).saturating_add(slack) {
                                                continue;
                                            }
                                            let d_clamped = clamp_depth(d);
                                            if let Some(c) = cd.as_deref_mut()
                                                && d <= i32::from(c[i]).saturating_add(slack)
                                            {
                                                c[i] = d_clamped;
                                            }
                                            dd[i] = d_clamped;
                                            di[i] = pen;
                                            dc[i] = pack_rgba_le(src_px[i]);
                                        }
                                    }
                                }
                                SpriteDepth::Trim { left, .. } => {
                                    for i in 0..len {
                                        let byte = depth_bytes.map_or(255, |db| {
                                            db.get(src_row + s + i).copied().unwrap_or(255)
                                        });
                                        let Some(d) = depth_table.trim_with_stand(
                                            trim_stand_y,
                                            (px_start + i as i32).saturating_sub(left),
                                            byte,
                                        ) else {
                                            continue;
                                        };
                                        if d > i32::from(dd[i]).saturating_add(slack) {
                                            continue;
                                        }
                                        let d_clamped = clamp_depth(d);
                                        if let Some(c) = cd.as_deref_mut()
                                            && d <= i32::from(c[i]).saturating_add(slack)
                                        {
                                            c[i] = d_clamped;
                                        }
                                        dd[i] = d_clamped;
                                        di[i] = pen;
                                        dc[i] = pack_rgba_le(src_px[i]);
                                    }
                                }
                            },
                            Some((tr, tg, tb)) => {
                                for i in 0..len {
                                    let byte = depth_bytes.map_or(255, |db| {
                                        db.get(src_row + s + i).copied().unwrap_or(255)
                                    });
                                    let Some(d) = eval_sprite_depth(
                                        depth_table,
                                        sprite_depth,
                                        trim_stand_y,
                                        px_start + i as i32,
                                        byte,
                                    ) else {
                                        continue;
                                    };
                                    if d > i32::from(dd[i]).saturating_add(slack) {
                                        continue;
                                    }
                                    let d_clamped = clamp_depth(d);
                                    if let Some(c) = cd.as_deref_mut()
                                        && d <= i32::from(c[i]).saturating_add(slack)
                                    {
                                        c[i] = d_clamped;
                                    }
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
                        }
                    } else {
                        for i in 0..len {
                            let px = src_px[i];
                            let a = px[3];
                            if a < FAINT {
                                continue;
                            }
                            let byte = depth_bytes
                                .map_or(255, |db| db.get(src_row + s + i).copied().unwrap_or(255));
                            let Some(d) = eval_sprite_depth(
                                depth_table,
                                sprite_depth,
                                trim_stand_y,
                                px_start + i as i32,
                                byte,
                            ) else {
                                continue;
                            };
                            if d > i32::from(dd[i]).saturating_add(slack) {
                                continue;
                            }
                            let d_clamped = clamp_depth(d);
                            if let Some(c) = cd.as_deref_mut()
                                && d <= i32::from(c[i]).saturating_add(slack)
                            {
                                c[i] = d_clamped;
                            }
                            let rgb = match light_rows {
                                None => [px[0], px[1], px[2]],
                                Some((tr, tg, tb)) => [
                                    tr[usize::from(px[0] >> 3)],
                                    tg[usize::from(px[1] >> 2)],
                                    tb[usize::from(px[2] >> 3)],
                                ],
                            };
                            dd[i] = d_clamped;
                            di[i] = pen;
                            if a == 255 {
                                dc[i] = pack_rgb(rgb);
                            } else {
                                dc[i] = blend565_packed(table, rgb, dc[i], a);
                            }
                        }
                    }
                }
            } else {
                for span in row_spans.iter().rev() {
                    let fs = (img_w - span.end as usize).max(ix_base);
                    let fe = (img_w - span.start as usize).min(ix_end);
                    if fs >= fe {
                        continue;
                    }
                    let dst_off = dst_base + (fs - ix_base);
                    let px_start = (x0 + (fs - ix_base)) as i32;
                    let len = fe - fs;
                    let dc = &mut self.color[dst_off..dst_off + len];
                    let dd = &mut self.depth[dst_off..dst_off + len];
                    let di = &mut self.ids[dst_off..dst_off + len];
                    let mut cd = self
                        .censor_depth
                        .as_deref_mut()
                        .map(|m| &mut m[dst_off..dst_off + len]);
                    for i in 0..len {
                        let ix = img_w - 1 - (fs + i);
                        let source = src_row + ix;
                        let px = rgba[source];
                        let a = px[3];
                        if !span.all_opaque && a < FAINT {
                            continue;
                        }
                        let byte =
                            depth_bytes.map_or(255, |db| db.get(source).copied().unwrap_or(255));
                        let Some(d) = eval_sprite_depth(
                            depth_table,
                            sprite_depth,
                            trim_stand_y,
                            px_start + i as i32,
                            byte,
                        ) else {
                            continue;
                        };
                        if d > i32::from(dd[i]).saturating_add(slack) {
                            continue;
                        }
                        let d_clamped = clamp_depth(d);
                        if let Some(c) = cd.as_deref_mut()
                            && d <= i32::from(c[i]).saturating_add(slack)
                        {
                            c[i] = d_clamped;
                        }
                        let rgb = match light_rows {
                            None => [px[0], px[1], px[2]],
                            Some((tr, tg, tb)) => [
                                tr[usize::from(px[0] >> 3)],
                                tg[usize::from(px[1] >> 2)],
                                tb[usize::from(px[2] >> 3)],
                            ],
                        };
                        dd[i] = d_clamped;
                        di[i] = pen;
                        if span.all_opaque || a == 255 {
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
    pub(crate) fn blit_depth_sprite_tinted(
        &mut self,
        image: &Image,
        spans: &RowSpans,
        at: [i32; 2],
        flip: bool,
        slack: i32,
        columns: Option<[i32; 2]>,
        pen: Option<u16>,
        depth: impl Fn(i32, i32, u8) -> Option<i32>,
    ) {
        self.blit_depth_sprite_mapped(
            image,
            spans,
            at,
            flip,
            slack,
            columns,
            pen,
            depth,
            tint_blocked,
        );
    }

    /// [`Self::blit_depth_sprite_tinted`] through any palette transform.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn blit_depth_sprite_mapped(
        &mut self,
        image: &Image,
        spans: &RowSpans,
        at: [i32; 2],
        flip: bool,
        slack: i32,
        columns: Option<[i32; 2]>,
        pen: Option<u16>,
        depth: impl Fn(i32, i32, u8) -> Option<i32>,
        map: impl Fn([u8; 3]) -> [u8; 3],
    ) {
        let Some((x0, x1, ax, left_skip, _, _)) = clip_x(at[0], image.width, self.width, columns)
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
        let width = self.width;
        let img_w = image.width;
        let rgba = image.rgba.as_chunks::<4>().0;
        let depth_bytes = image.depth.as_deref();
        let table = blend_table();
        let pen = encode_id(pen);
        let ix_base = (x0 as i64 - ax) as usize + left_skip;
        let ix_end = ix_base + (x1 - x0);
        for py in y0..y1 {
            let sy = py as i32;
            let iy = (py as i64 - ay) as usize;
            let row_spans = spans.row(iy);
            if row_spans.is_empty() {
                continue;
            }
            let src_row = iy * img_w;
            let dst_base = (py - self.y0) * width + x0;
            for span in row_spans {
                let (fs, fe) = if flip {
                    (
                        (img_w - span.end as usize).max(ix_base),
                        (img_w - span.start as usize).min(ix_end),
                    )
                } else {
                    (
                        (span.start as usize).max(ix_base),
                        (span.end as usize).min(ix_end),
                    )
                };
                if fs >= fe {
                    continue;
                }
                let dst_off = dst_base + (fs - ix_base);
                let px_start = (x0 + (fs - ix_base)) as i32;
                let len = fe - fs;
                let dc = &mut self.color[dst_off..dst_off + len];
                let dd = &mut self.depth[dst_off..dst_off + len];
                let di = &mut self.ids[dst_off..dst_off + len];
                let mut cd = self
                    .censor_depth
                    .as_deref_mut()
                    .map(|m| &mut m[dst_off..dst_off + len]);
                for i in 0..len {
                    let ix = if flip { img_w - 1 - (fs + i) } else { fs + i };
                    let source = src_row + ix;
                    let px = rgba[source];
                    let a = px[3];
                    if !span.all_opaque && a < FAINT {
                        continue;
                    }
                    let byte = depth_bytes.map_or(255, |db| db.get(source).copied().unwrap_or(255));
                    let Some(d) = depth(px_start + i as i32, sy, byte) else {
                        continue;
                    };
                    if d > i32::from(dd[i]).saturating_add(slack) {
                        continue;
                    }
                    let d_clamped = clamp_depth(d);
                    if let Some(c) = cd.as_deref_mut()
                        && d <= i32::from(c[i]).saturating_add(slack)
                    {
                        c[i] = d_clamped;
                    }
                    let rgb = map([px[0], px[1], px[2]]);
                    dd[i] = d_clamped;
                    di[i] = pen;
                    if span.all_opaque || a == 255 {
                        dc[i] = pack_rgb(rgb);
                    } else {
                        dc[i] = blend565_packed(table, rgb, dc[i], a);
                    }
                }
            }
        }
    }

    pub(crate) fn shade_mask(
        &mut self,
        mask: &crate::shadows::Mask,
        at: [i32; 2],
        strength: i32,
        row_at_least: impl Fn(i32) -> i32,
    ) {
        if mask.width == 0 || mask.height == 0 {
            return;
        }
        let (x0, x1, ax) = clip_span(at[0], mask.width, self.width);
        let (mut y0, mut y1, ay) = clip_span(at[1], mask.height, self.height);
        y0 = y0.max(self.y0);
        y1 = y1.min(self.y1);
        let (x0, x1) = self.window_x(x0, x1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let width = self.width;
        let lt = light::tables();
        let mx_base = (x0 as i64 - ax) as usize;
        let len = x1 - x0;
        for py in y0..y1 {
            let my = (py as i64 - ay) as usize;
            let at_least = row_at_least(py as i32);
            let dst_off = (py - self.y0) * width + x0;
            let dst_depth = &self.depth[dst_off..dst_off + len];
            let dst_color = &mut self.color[dst_off..dst_off + len];
            for i in 0..len {
                if let Some(s) = mask.shade(mx_base + i, my, strength)
                    && i32::from(dst_depth[i]) >= at_least
                {
                    dst_color[i] =
                        pack_rgb(Light::from_sum(s).apply_with(lt, unpack_rgb(dst_color[i])));
                }
            }
        }
    }
}

#[inline]
fn eval_sprite_depth(
    depth_table: &Depth,
    sprite_depth: SpriteDepth,
    trim_stand_y: i32,
    sx: i32,
    byte: u8,
) -> Option<i32> {
    match sprite_depth {
        SpriteDepth::Flat(d) => Some(d),
        SpriteDepth::Sprite(anchor) => depth_table.sprite(anchor, byte),
        SpriteDepth::Trim { left, .. } => {
            depth_table.trim_with_stand(trim_stand_y, sx.saturating_sub(left), byte)
        }
    }
}

/// Branchless 8-pixel opaque fast path for unlit flat-depth sprite spans
/// using safe portable SIMD (`wide::u16x8` + `wide::u32x4`).
#[inline(never)]
pub(super) fn blit_opaque_flat_depth_unlit(
    src_px: &[[u8; 4]],
    dc: &mut [u32],
    dd: &mut [u16],
    di: &mut [u16],
    d: i32,
    slack: i32,
    pen: u16,
) {
    let threshold = i64::from(d) - i64::from(slack);
    if threshold > i64::from(u16::MAX) {
        return;
    }
    let d_clamped = clamp_depth(d);
    if threshold <= 0 {
        dd.fill(d_clamped);
        di.fill(pen);
        for (dst, &src) in dc.iter_mut().zip(src_px.iter()) {
            *dst = pack_rgba_le(src);
        }
        return;
    }
    let threshold_u16 = threshold as u16;
    let thresh_v = u16x8::splat(threshold_u16);
    let d_clamped_v = u16x8::splat(d_clamped);
    let pen_v = u16x8::splat(pen);
    let (dd_chunks, dd_rem) = dd.as_chunks_mut::<8>();
    let (dc_chunks, dc_rem) = dc.as_chunks_mut::<8>();
    let (di_chunks, di_rem) = di.as_chunks_mut::<8>();
    let (src_chunks, src_rem) = src_px.as_chunks::<8>();
    for (((ddc, dcc), dic), srcc) in dd_chunks
        .iter_mut()
        .zip(dc_chunks.iter_mut())
        .zip(di_chunks.iter_mut())
        .zip(src_chunks.iter())
    {
        let d_dst = u16x8::new(*ddc);
        // Exact unsigned `threshold_u16 <= d_dst`: `max(d_dst, threshold) == d_dst`.
        let mask16 = d_dst.max(thresh_v).cmp_eq(d_dst);
        *ddc = mask16.blend(d_clamped_v, d_dst).to_array();
        let i_dst = u16x8::new(*dic);
        *dic = mask16.blend(pen_v, i_dst).to_array();
        let m_arr = mask16.to_array();
        let mask_lo = u32x4::new([
            i32::from(m_arr[0] as i16) as u32,
            i32::from(m_arr[1] as i16) as u32,
            i32::from(m_arr[2] as i16) as u32,
            i32::from(m_arr[3] as i16) as u32,
        ]);
        let mask_hi = u32x4::new([
            i32::from(m_arr[4] as i16) as u32,
            i32::from(m_arr[5] as i16) as u32,
            i32::from(m_arr[6] as i16) as u32,
            i32::from(m_arr[7] as i16) as u32,
        ]);
        let c_src_lo = u32x4::new([
            pack_rgba_le(srcc[0]),
            pack_rgba_le(srcc[1]),
            pack_rgba_le(srcc[2]),
            pack_rgba_le(srcc[3]),
        ]);
        let c_dst_lo = u32x4::new([dcc[0], dcc[1], dcc[2], dcc[3]]);
        let c_out_lo = mask_lo.blend(c_src_lo, c_dst_lo).to_array();
        dcc[0..4].copy_from_slice(&c_out_lo);
        let c_src_hi = u32x4::new([
            pack_rgba_le(srcc[4]),
            pack_rgba_le(srcc[5]),
            pack_rgba_le(srcc[6]),
            pack_rgba_le(srcc[7]),
        ]);
        let c_dst_hi = u32x4::new([dcc[4], dcc[5], dcc[6], dcc[7]]);
        let c_out_hi = mask_hi.blend(c_src_hi, c_dst_hi).to_array();
        dcc[4..8].copy_from_slice(&c_out_hi);
    }
    for (((d_out, c_out), i_out), &src) in dd_rem
        .iter_mut()
        .zip(dc_rem.iter_mut())
        .zip(di_rem.iter_mut())
        .zip(src_rem.iter())
    {
        if threshold_u16 <= *d_out {
            *d_out = d_clamped;
            *i_out = pen;
            *c_out = pack_rgba_le(src);
        }
    }
}

/// Branchless 8-pixel opaque fast path for unlit per-pixel depth-buffer sprites
/// using safe portable SIMD (`wide::i32x4`, `wide::u32x4`, `wide::u16x8`).
#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub(super) fn blit_opaque_sprite_depth_unlit(
    src_px: &[[u8; 4]],
    db_slice: &[u8],
    dc: &mut [u32],
    dd: &mut [u16],
    di: &mut [u16],
    anchor_depth: i32,
    slack: i32,
    pen: u16,
    sprite_bytes: &[i32; 255],
) {
    let slack_v = i32x4::splat(slack);
    let zero_v = i32x4::splat(0);
    let max_d_v = i32x4::splat(EMPTY);
    let byte_limit_v = i32x4::splat(255);
    let pen_v = u16x8::splat(pen);
    let (db_chunks, db_rem) = db_slice.as_chunks::<8>();
    let (dd_chunks, dd_rem) = dd.as_chunks_mut::<8>();
    let (dc_chunks, dc_rem) = dc.as_chunks_mut::<8>();
    let (di_chunks, di_rem) = di.as_chunks_mut::<8>();
    let (src_chunks, src_rem) = src_px.as_chunks::<8>();
    for ((((dbc, ddc), dcc), dic), srcc) in db_chunks
        .iter()
        .zip(dd_chunks.iter_mut())
        .zip(dc_chunks.iter_mut())
        .zip(di_chunks.iter_mut())
        .zip(src_chunks.iter())
    {
        if *dbc == [255u8; 8] {
            continue;
        }
        // Low 4 pixels (0..4)
        let b_lo = i32x4::new([
            i32::from(dbc[0]),
            i32::from(dbc[1]),
            i32::from(dbc[2]),
            i32::from(dbc[3]),
        ]);
        let d_lo = i32x4::new([
            anchor_depth.saturating_add(sprite_bytes[usize::from(dbc[0].min(254))]),
            anchor_depth.saturating_add(sprite_bytes[usize::from(dbc[1].min(254))]),
            anchor_depth.saturating_add(sprite_bytes[usize::from(dbc[2].min(254))]),
            anchor_depth.saturating_add(sprite_bytes[usize::from(dbc[3].min(254))]),
        ]);
        let dst_d_lo = i32x4::new([
            i32::from(ddc[0]),
            i32::from(ddc[1]),
            i32::from(ddc[2]),
            i32::from(ddc[3]),
        ]);
        let pass_lo = b_lo.cmp_lt(byte_limit_v) & !d_lo.cmp_gt(dst_d_lo + slack_v);
        let clamped_lo = d_lo.max(zero_v).min(max_d_v).to_array();

        // High 4 pixels (4..8)
        let b_hi = i32x4::new([
            i32::from(dbc[4]),
            i32::from(dbc[5]),
            i32::from(dbc[6]),
            i32::from(dbc[7]),
        ]);
        let d_hi = i32x4::new([
            anchor_depth.saturating_add(sprite_bytes[usize::from(dbc[4].min(254))]),
            anchor_depth.saturating_add(sprite_bytes[usize::from(dbc[5].min(254))]),
            anchor_depth.saturating_add(sprite_bytes[usize::from(dbc[6].min(254))]),
            anchor_depth.saturating_add(sprite_bytes[usize::from(dbc[7].min(254))]),
        ]);
        let dst_d_hi = i32x4::new([
            i32::from(ddc[4]),
            i32::from(ddc[5]),
            i32::from(ddc[6]),
            i32::from(ddc[7]),
        ]);
        let pass_hi = b_hi.cmp_lt(byte_limit_v) & !d_hi.cmp_gt(dst_d_hi + slack_v);
        let clamped_hi = d_hi.max(zero_v).min(max_d_v).to_array();

        let p_lo_arr = pass_lo.to_array();
        let p_hi_arr = pass_hi.to_array();
        let mask16 = u16x8::new([
            p_lo_arr[0] as u16,
            p_lo_arr[1] as u16,
            p_lo_arr[2] as u16,
            p_lo_arr[3] as u16,
            p_hi_arr[0] as u16,
            p_hi_arr[1] as u16,
            p_hi_arr[2] as u16,
            p_hi_arr[3] as u16,
        ]);
        let d_new = u16x8::new([
            clamped_lo[0] as u16,
            clamped_lo[1] as u16,
            clamped_lo[2] as u16,
            clamped_lo[3] as u16,
            clamped_hi[0] as u16,
            clamped_hi[1] as u16,
            clamped_hi[2] as u16,
            clamped_hi[3] as u16,
        ]);
        let d_dst16 = u16x8::new(*ddc);
        *ddc = mask16.blend(d_new, d_dst16).to_array();
        let i_dst16 = u16x8::new(*dic);
        *dic = mask16.blend(pen_v, i_dst16).to_array();

        let mask_u32_lo = u32x4::new(p_lo_arr.map(|v| v as u32));
        let c_src_lo = u32x4::new([
            pack_rgba_le(srcc[0]),
            pack_rgba_le(srcc[1]),
            pack_rgba_le(srcc[2]),
            pack_rgba_le(srcc[3]),
        ]);
        let c_dst_lo = u32x4::new([dcc[0], dcc[1], dcc[2], dcc[3]]);
        dcc[0..4].copy_from_slice(&mask_u32_lo.blend(c_src_lo, c_dst_lo).to_array());

        let mask_u32_hi = u32x4::new(p_hi_arr.map(|v| v as u32));
        let c_src_hi = u32x4::new([
            pack_rgba_le(srcc[4]),
            pack_rgba_le(srcc[5]),
            pack_rgba_le(srcc[6]),
            pack_rgba_le(srcc[7]),
        ]);
        let c_dst_hi = u32x4::new([dcc[4], dcc[5], dcc[6], dcc[7]]);
        dcc[4..8].copy_from_slice(&mask_u32_hi.blend(c_src_hi, c_dst_hi).to_array());
    }
    for ((((&b, d_out), c_out), i_out), &src) in db_rem
        .iter()
        .zip(dd_rem.iter_mut())
        .zip(dc_rem.iter_mut())
        .zip(di_rem.iter_mut())
        .zip(src_rem.iter())
    {
        if b == 255 {
            continue;
        }
        let d = anchor_depth.saturating_add(sprite_bytes[usize::from(b)]);
        if d <= i32::from(*d_out) + slack {
            *d_out = clamp_depth(d);
            *i_out = pen;
            *c_out = pack_rgba_le(src);
        }
    }
}
