//! Drawing into a canvas: sprites, walls, floors, water and grass, and the
//! per-pixel depth test.

use super::*;

impl Canvas {
    /// Draws `image` with its top-left corner at `at`, mirrored left to
    /// right if `flip`. `depth` gives each pixel's depth from its screen
    /// position and its depth byte (255 for an image without depth).
    ///
    /// A pixel that is not fully transparent and passes the depth test
    /// writes its depth. A fully opaque one also writes its color; a partly
    /// transparent one blends its color over what is there. So a farther
    /// pixel drawn later never shows through a nearer soft edge, as in the
    /// old prototype's blitter (`legacy-final:crates/sims-render`).
    ///
    /// `at` may be anywhere: the image is clipped to the canvas with wide
    /// arithmetic, so far-off positions draw nothing rather than overflow.
    pub fn draw(
        &mut self,
        image: &Image,
        at: [i32; 2],
        flip: bool,
        depth: impl Fn(i32, i32, u8) -> i32,
    ) {
        self.draw_lit(image, at, flip, Light::FULL, |x, y, b| Some(depth(x, y, b)));
    }

    /// [`Canvas::draw`] under a light: each pixel's color is darkened by
    /// `light` before it is written or blended. A pixel whose depth is
    /// None is not drawn, nor is one fainter than [`FAINT`].
    pub fn draw_lit(
        &mut self,
        image: &Image,
        at: [i32; 2],
        flip: bool,
        light: Light,
        depth: impl Fn(i32, i32, u8) -> Option<i32>,
    ) {
        let tables = light::tables();
        self.blit(
            image,
            at,
            flip,
            |_, _, rgb| light.apply_with(tables, rgb),
            0,
            depth,
        );
    }

    /// Draws an image through the original's red-tinted blocked-placement
    /// palette (`0x42242f` → `0x4b44eb(1)` → `0x4c76d1` → `0x4b9425(3, 0.9)`
    /// → `0x49bd78`), used for invalid Buy Mode previews.
    pub fn draw_tinted(
        &mut self,
        image: &Image,
        at: [i32; 2],
        flip: bool,
        depth: impl Fn(i32, i32, u8) -> Option<i32>,
    ) {
        self.blit(image, at, flip, |_, _, rgb| tint_blocked(rgb), 0, depth);
    }

    /// Draws an image through the original's pointer palette, as an
    /// object under the pointer or with its menu open draws (object
    /// `+0x114` bit 0 → draw context `+0x35` at `0x437a9c` → the palette
    /// at `+0x620` in the blitter, `0x4c7740..0x4c779c`): see
    /// [`tint_pointed`]. The room's light is not applied.
    pub fn draw_pointed(
        &mut self,
        image: &Image,
        at: [i32; 2],
        flip: bool,
        depth: impl Fn(i32, i32, u8) -> Option<i32>,
    ) {
        self.blit(image, at, flip, |_, _, rgb| tint_pointed(rgb), 0, depth);
    }

    /// Draws an image whose light changes from pixel to pixel: `light`
    /// gives it for each image pixel (column, row), as a lamp's pool does
    /// on a floor. Otherwise as [`Canvas::draw_lit`], unflipped.
    pub fn draw_shaded(
        &mut self,
        image: &Image,
        at: [i32; 2],
        light: impl Fn(usize, usize) -> Light,
        depth: impl Fn(i32, i32, u8) -> Option<i32>,
    ) {
        let tables = light::tables();
        self.blit(
            image,
            at,
            false,
            |ix, iy, rgb| light(ix, iy).apply_with(tables, rgb),
            0,
            depth,
        );
    }

    /// Draws a wall: as [`Canvas::draw_lit`], but a pixel up to one unit
    /// farther than what is there still wins, as in the original's wall
    /// blitter (0x4c4907).
    pub fn draw_wall(
        &mut self,
        image: &Image,
        at: [i32; 2],
        light: Light,
        depth: impl Fn(i32, i32) -> i32,
    ) {
        self.draw_wall_shaded(image, at, |_, _| light, depth);
    }

    /// [`Canvas::draw_wall`] with each pixel's light given by its place
    /// in the image (column, row), as a lamp's pool on a wall gives it.
    pub fn draw_wall_shaded(
        &mut self,
        image: &Image,
        at: [i32; 2],
        light: impl Fn(usize, usize) -> Light,
        depth: impl Fn(i32, i32) -> i32,
    ) {
        let tables = light::tables();
        self.blit(
            image,
            at,
            false,
            |ix, iy, rgb| light(ix, iy).apply_with(tables, rgb),
            1,
            |x, y, _| Some(depth(x, y)),
        );
    }

    /// Draws an image whose pixels each take their depth from `depth`
    /// (screen column, row, the image's depth byte there), under `light`,
    /// winning up to one unit farther as [`Canvas::draw_wall`] does: the
    /// original's blitter for a cut wall's trim (0x49ecbc).
    pub fn draw_layered(
        &mut self,
        image: &Image,
        at: [i32; 2],
        light: Light,
        depth: impl Fn(i32, i32, u8) -> Option<i32>,
    ) {
        let tables = light::tables();
        self.blit(
            image,
            at,
            false,
            |_, _, rgb| light.apply_with(tables, rgb),
            1,
            depth,
        );
    }

    /// Like [`Canvas::draw_layered`], clipped horizontally to screen columns
    /// `columns` (`[from, to)`) without copying `image`.
    #[cfg(test)]
    pub(crate) fn draw_layered_clipped(
        &mut self,
        image: &Image,
        at: [i32; 2],
        light: Light,
        columns: Option<[i32; 2]>,
        depth: impl Fn(i32, i32, u8) -> Option<i32>,
    ) {
        let tables = light::tables();
        self.blit_clipped(
            image,
            at,
            false,
            |_, _, rgb| light.apply_with(tables, rgb),
            1,
            columns,
            depth,
        );
    }

    /// Draws a floor tile (whole or split-tile sub-rectangle `sub_rect =
    /// Some([ix0, iy0, ix1, iy1])`) with row-only depth computed once per row,
    /// avoiding `Image::clone()` for both whole and split floors.
    #[cfg(test)]
    pub(crate) fn draw_floor_shaded(
        &mut self,
        image: &Image,
        at: [i32; 2],
        sub_rect: Option<[usize; 4]>,
        light: impl Fn(usize, usize) -> Light,
        row_depth: impl Fn(i32) -> i32,
    ) {
        self.blit_row_depth(image, at, light, None, sub_rect, None, row_depth);
    }

    /// Like [`Canvas::draw_floor_shaded`], additionally clipping output rows to
    /// `[0, clip_bottom)` (matching `Sims.exe`'s active house viewport clip at
    /// `0x4c81b1`–`0x4c81c0`).
    #[cfg(test)]
    pub(crate) fn draw_floor_shaded_clipped(
        &mut self,
        image: &Image,
        at: [i32; 2],
        sub_rect: Option<[usize; 4]>,
        clip_bottom: i32,
        light: impl Fn(usize, usize) -> Light,
        row_depth: impl Fn(i32) -> i32,
    ) {
        self.blit_row_depth(
            image,
            at,
            light,
            None,
            sub_rect,
            Some(clip_bottom),
            row_depth,
        );
    }

    /// Draws a pond/natural water overlay tile (`Arry 10`, `0x4c1eea`–`0x4c2059`
    /// → `0x4c6594`), where each pixel's alpha channel holds the raw 8-bit mask
    /// from the SPR2 depth channel:
    /// - `a >> 3 == 0` (`a < 8`): skipped completely;
    /// - `1 <= (a >> 3) < 31`: blended over the canvas via the 5-bit `0x49a60b`
    ///   table (`blend565_with`) and unconditionally writes row depth `row_depth(y)`;
    /// - `a >> 3 >= 31` (`a >= 248`): opaque copy and unconditionally writes
    ///   row depth `row_depth(y)`.
    ///
    /// Output rows are clipped to `[0, clip_bottom)` (`0x4c1a4a`–`0x4c1a8c`).
    #[cfg(test)]
    pub(crate) fn draw_water_overlay(
        &mut self,
        image: &Image,
        at: [i32; 2],
        clip_bottom: i32,
        light: Light,
        row_depth: impl Fn(i32) -> i32,
    ) {
        let Some(pixels) = image.width.checked_mul(image.height) else {
            return;
        };
        if image.is_empty()
            || !self.has_pixel_storage()
            || pixels.checked_mul(4) != Some(image.rgba.len())
        {
            return;
        }
        let max_h = self.height.min(clip_bottom.max(0) as usize);
        let (x0, x1, ax) = clip_span(at[0], image.width, self.width);
        let (y0, y1, ay) = clip_span(at[1], image.height, max_h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        self.record_rect(x0 as i32, y0 as i32, x1 - x0, y1 - y0);
        let table = blend_table();
        let light_tables = light::tables();
        let pen = self.pen;
        let width = self.width;
        let img_w = image.width;
        let rgba = &image.rgba;
        for py in y0..y1 {
            let d = clamp_depth(row_depth(py as i32));
            let iy = (py as i64 - ay) as usize;
            let src_row = iy * img_w;
            let dst_row = py * width;
            let ix_start = (x0 as i64 - ax) as usize;
            for (offset, px) in (x0..x1).enumerate() {
                let pi = (src_row + ix_start + offset) * 4;
                let a = rgba[pi + 3];
                let a5 = a >> 3;
                if a5 == 0 {
                    continue;
                }
                let target = dst_row + px;
                self.depth[target] = d;
                self.ids[target] = pen;
                let rgb = light.apply_with(light_tables, [rgba[pi], rgba[pi + 1], rgba[pi + 2]]);
                if a5 >= 31 {
                    self.color[target] = pack_rgb(rgb);
                } else {
                    self.color[target] = blend565_packed(table, rgb, self.color[target], a);
                }
            }
        }
    }

    fn blit(
        &mut self,
        image: &Image,
        at: [i32; 2],
        flip: bool,
        color: impl Fn(usize, usize, [u8; 3]) -> [u8; 3],
        slack: i32,
        depth: impl Fn(i32, i32, u8) -> Option<i32>,
    ) {
        self.blit_clipped(image, at, flip, color, slack, None, depth);
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_clipped(
        &mut self,
        image: &Image,
        at: [i32; 2],
        flip: bool,
        color: impl Fn(usize, usize, [u8; 3]) -> [u8; 3],
        slack: i32,
        columns: Option<[i32; 2]>,
        depth: impl Fn(i32, i32, u8) -> Option<i32>,
    ) {
        // Clip in i64: the canvas and image sides fit, and so does any i32
        // position plus a side. Inside the canvas everything fits in i32.
        let pixels = image.width.checked_mul(image.height);
        if pixels.and_then(|n| n.checked_mul(4)) != Some(image.rgba.len())
            || pixels == Some(0)
            || self.color.is_empty()
        {
            return;
        }
        let Some((x0, x1, ax, left_skip, rect_x, rect_w)) =
            clip_x(at[0], image.width, self.width, columns)
        else {
            return;
        };
        self.record_rect(rect_x, at[1], rect_w, image.height);
        let (y0, y1, ay) = clip_span(at[1], image.height, self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let pen = self.pen;
        let width = self.width;
        let img_w = image.width;
        let rgba = &image.rgba;
        let depth_bytes = image.depth.as_deref();
        let table = blend_table();
        let slice_ok = (y1 - 1)
            .checked_mul(width)
            .and_then(|row| row.checked_add(x1))
            .is_some_and(|max_target| {
                max_target <= self.color.len()
                    && max_target <= self.depth.len()
                    && max_target <= self.ids.len()
            });
        for py in y0..y1 {
            let sy = py as i32;
            let iy = (py as i64 - ay) as usize;
            let src_row = iy * img_w;
            let ix_base = (x0 as i64 - ax) as usize + left_skip;
            if slice_ok {
                let dst_row = py * width;
                let dst_color = &mut self.color[dst_row + x0..dst_row + x1];
                let dst_depth = &mut self.depth[dst_row + x0..dst_row + x1];
                let dst_ids = &mut self.ids[dst_row + x0..dst_row + x1];
                let mut dst_censor = self
                    .censor_depth
                    .as_deref_mut()
                    .filter(|cd| cd.len() >= dst_row + x1)
                    .map(|cd| &mut cd[dst_row + x0..dst_row + x1]);
                for (offset, px) in (x0..x1).enumerate() {
                    let ix = if flip {
                        img_w - 1 - (ix_base + offset)
                    } else {
                        ix_base + offset
                    };
                    let source = src_row + ix;
                    let si = source * 4;
                    let a = rgba[si + 3];
                    if a < FAINT {
                        continue;
                    }
                    let byte = depth_bytes.map_or(255, |d| d.get(source).copied().unwrap_or(255));
                    let Some(d) = depth(px as i32, sy, byte) else {
                        continue;
                    };
                    if d > i32::from(dst_depth[offset]).saturating_add(slack) {
                        continue;
                    }
                    let d_clamped = clamp_depth(d);
                    if let Some(cd) = dst_censor.as_deref_mut()
                        && d <= i32::from(cd[offset]).saturating_add(slack)
                    {
                        cd[offset] = d_clamped;
                    }
                    let rgb = color(ix, iy, [rgba[si], rgba[si + 1], rgba[si + 2]]);
                    dst_depth[offset] = d_clamped;
                    dst_ids[offset] = pen;
                    if a == 255 {
                        dst_color[offset] = pack_rgb(rgb);
                    } else {
                        dst_color[offset] = blend565_packed(table, rgb, dst_color[offset], a);
                    }
                }
            } else {
                for (offset, px) in (x0..x1).enumerate() {
                    let ix = if flip {
                        img_w - 1 - (ix_base + offset)
                    } else {
                        ix_base + offset
                    };
                    let source = src_row + ix;
                    let si = source * 4;
                    let a = rgba[si + 3];
                    if a < FAINT {
                        continue;
                    }
                    let byte = depth_bytes.map_or(255, |d| d.get(source).copied().unwrap_or(255));
                    let Some(d) = depth(px as i32, sy, byte) else {
                        continue;
                    };
                    let target = py * width + px;
                    if d > i32::from(self.depth[target]).saturating_add(slack) {
                        continue;
                    }
                    self.note_censor_depth(target, d, slack);
                    let rgb = color(ix, iy, [rgba[si], rgba[si + 1], rgba[si + 2]]);
                    let pixel = &mut self.color[target];
                    self.depth[target] = clamp_depth(d);
                    self.ids[target] = pen;
                    if a == 255 {
                        *pixel = pack_rgb(rgb);
                    } else {
                        *pixel = blend565_packed(table, rgb, *pixel, a);
                    }
                }
            }
        }
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn blit_row_depth(
        &mut self,
        image: &Image,
        at: [i32; 2],
        light: impl Fn(usize, usize) -> Light,
        columns: Option<[i32; 2]>,
        sub_rect: Option<[usize; 4]>,
        clip_bottom: Option<i32>,
        row_depth: impl Fn(i32) -> i32,
    ) {
        let pixels = image.width.checked_mul(image.height);
        if pixels.and_then(|n| n.checked_mul(4)) != Some(image.rgba.len())
            || pixels == Some(0)
            || self.color.is_empty()
        {
            return;
        }
        let Some((mut x0, mut x1, ax, left_skip, rect_x, rect_w)) =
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
            let sub_x0 = base_x.saturating_add(wide(ix0)).clamp(0, lim_x) as usize;
            let sub_x1 = base_x.saturating_add(wide(ix1)).clamp(0, lim_x) as usize;
            let sub_y0 = ay.saturating_add(wide(iy0)).clamp(0, lim_y) as usize;
            let sub_y1 = ay.saturating_add(wide(iy1)).clamp(0, lim_y) as usize;
            x0 = x0.max(sub_x0);
            x1 = x1.min(sub_x1);
            y0 = y0.max(sub_y0);
            y1 = y1.min(sub_y1);
        }
        if clip_bottom.is_some() {
            if x0 >= x1 || y0 >= y1 {
                return;
            }
            self.record_rect(x0 as i32, y0 as i32, x1 - x0, y1 - y0);
        } else {
            self.record_rect(rect_x, at[1], rect_w, image.height);
            if x0 >= x1 || y0 >= y1 {
                return;
            }
        }
        let pen = self.pen;
        let width = self.width;
        let img_w = image.width;
        let rgba = &image.rgba;
        let table = blend_table();
        let light_tables = light::tables();
        let slice_ok = (y1 - 1)
            .checked_mul(width)
            .and_then(|row| row.checked_add(x1))
            .is_some_and(|max_target| {
                max_target <= self.color.len()
                    && max_target <= self.depth.len()
                    && max_target <= self.ids.len()
            });
        for py in y0..y1 {
            let sy = py as i32;
            let d = row_depth(sy);
            let d_clamped = clamp_depth(d);
            let iy = (py as i64 - ay) as usize;
            let src_row = iy * img_w;
            let ix_base = (x0 as i64 - ax) as usize + left_skip;
            if slice_ok {
                let dst_row = py * width;
                let dst_color = &mut self.color[dst_row + x0..dst_row + x1];
                let dst_depth = &mut self.depth[dst_row + x0..dst_row + x1];
                let dst_ids = &mut self.ids[dst_row + x0..dst_row + x1];
                for offset in 0..(x1 - x0) {
                    let ix = ix_base + offset;
                    let si = (src_row + ix) * 4;
                    let a = rgba[si + 3];
                    if a < FAINT {
                        continue;
                    }
                    if d > i32::from(dst_depth[offset]) {
                        continue;
                    }
                    let rgb = light(ix, iy)
                        .apply_with(light_tables, [rgba[si], rgba[si + 1], rgba[si + 2]]);
                    dst_depth[offset] = d_clamped;
                    dst_ids[offset] = pen;
                    if a == 255 {
                        dst_color[offset] = pack_rgb(rgb);
                    } else {
                        dst_color[offset] = blend565_packed(table, rgb, dst_color[offset], a);
                    }
                }
            } else {
                for (offset, px) in (x0..x1).enumerate() {
                    let ix = ix_base + offset;
                    let si = (src_row + ix) * 4;
                    let a = rgba[si + 3];
                    if a < FAINT {
                        continue;
                    }
                    let target = py * width + px;
                    if d > i32::from(self.depth[target]) {
                        continue;
                    }
                    let rgb = light(ix, iy)
                        .apply_with(light_tables, [rgba[si], rgba[si + 1], rgba[si + 2]]);
                    let pixel = &mut self.color[target];
                    self.depth[target] = d_clamped;
                    self.ids[target] = pen;
                    if a == 255 {
                        *pixel = pack_rgb(rgb);
                    } else {
                        *pixel = blend565_packed(table, rgb, *pixel, a);
                    }
                }
            }
        }
    }

    /// Writes a 4-pixel horizontal grass span starting at `(x, y)` with
    /// Plots a four-pixel horizontal grass span of pre-packed `0x00RRGGBB`
    /// colors at `(x..x+4, y)` with constant `depth` (already clamped to
    /// `[0, EMPTY]` in `depth_clamped`).
    #[cfg(test)]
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
        if py >= self.height {
            return;
        }
        let pen = self.pen;
        if x >= 0
            && (x as usize).saturating_add(4) <= self.width
            && let Some(start) = py
                .checked_mul(self.width)
                .and_then(|row| row.checked_add(x as usize))
            && let Some(end) = start.checked_add(4)
            && end <= self.depth.len()
            && end <= self.color.len()
            && end <= self.ids.len()
        {
            // Native `0x49da21` (`0x49daa4..0x49dabe`) writes grass columns
            // unconditionally (no depth test) in back-to-front diagonal tile
            // order (`0x4ad4bd` -> `0x4aee4c`).
            self.depth[start..end].fill(depth_clamped);
            self.color[start..end].copy_from_slice(&pixels);
            self.ids[start..end].fill(pen);
            return;
        }
        for (i, &packed) in pixels.iter().enumerate() {
            let Some(px) = x
                .checked_add(i as i32)
                .and_then(|v| usize::try_from(v).ok())
            else {
                continue;
            };
            if px < self.width {
                let target = py * self.width + px;
                self.depth[target] = depth_clamped;
                self.ids[target] = pen;
                self.color[target] = packed;
            }
        }
    }

    /// Plots a vertical grass blade at column `x` for rows `top..=bottom`
    /// (`top >= 0`, `bottom < height`), writing color and depth unconditionally
    /// (`0x49d902`: `0x49d99b..0x49d9b3`, `0x49da00..0x49da13`).
    #[cfg(test)]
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
        if depth > i32::from(u16::MAX) || top > bottom || self.height == 0 {
            return;
        }
        let Ok(px) = usize::try_from(x) else {
            return;
        };
        if px >= self.width {
            return;
        }
        let Ok(bottom_usize) = usize::try_from(bottom) else {
            return;
        };
        let y0 = top.max(0) as usize;
        let y1 = bottom_usize.min(self.height - 1);
        if y0 > y1 {
            return;
        }
        let width = self.width;
        let pen = self.pen;
        for py in y0..=y1 {
            let idx = py * width + px;
            self.depth[idx] = depth_clamped;
            self.ids[idx] = pen;
            self.color[idx] = packed;
        }
    }

    /// Writes a pixel that passed its depth test: its depth, and its
    /// colour, straight-alpha blended by `a` if it is not opaque. Used for
    /// 3D mesh pixels ([`Canvas::put`]), which do not go through the SPR2
    /// 5-5-5 lookup table.
    fn write(&mut self, target: usize, rgb: [u8; 3], a: u8, d: i32) {
        let pixel = &mut self.color[target];
        self.depth[target] = clamp_depth(d);
        self.ids[target] = self.pen;
        if a == 255 {
            *pixel = pack_rgb(rgb);
        } else {
            let a = u32::from(a);
            let inv = 255 - a;
            let [dr, dg, db] = unpack_rgb(*pixel);
            let r = ((u32::from(rgb[0]) * a + u32::from(dr) * inv + 127) / 255) as u8;
            let g = ((u32::from(rgb[1]) * a + u32::from(dg) * inv + 127) / 255) as u8;
            let b = ((u32::from(rgb[2]) * a + u32::from(db) * inv + 127) / 255) as u8;
            *pixel = pack_rgb([r, g, b]);
        }
    }

    /// The index of pixel (`x`, `y`), if it is on the canvas.
    pub(super) fn index(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        (x < self.width && y < self.height).then(|| y * self.width + x)
    }

    /// Whether a sprite pixel at depth `d` on (`x`, `y`) would be drawn:
    /// it is on the canvas and no farther than what is there.
    pub fn passes(&self, x: i32, y: i32, d: i32) -> bool {
        self.index(x, y)
            .is_some_and(|i| d <= i32::from(self.depth[i]))
    }

    /// Row-indexed depth check for an in-bounds pixel at `row_start + x`,
    /// avoiding repeated `i32 -> usize` conversions and row multiplies inside
    /// scanline loops.
    #[inline]
    pub fn depth_passes_at(&self, row_start: usize, x: usize, d: i32) -> bool {
        x < self.width
            && self
                .depth
                .get(row_start.saturating_add(x))
                .is_some_and(|&cur| d <= i32::from(cur))
    }

    /// Writes a straight-alpha pixel at precomputed index `idx = y * width + x`
    /// whose depth `d` already passed [`Canvas::depth_passes_at`]. Returns
    /// `false` when fainter than [`FAINT`] or out of bounds.
    #[inline]
    pub fn put_passed_at(&mut self, idx: usize, rgba: [u8; 4], d: i32) -> bool {
        let [r, g, b, a] = rgba;
        if a < FAINT || idx >= self.color.len() || idx >= self.depth.len() || idx >= self.ids.len()
        {
            return false;
        }
        self.write(idx, [r, g, b], a, d);
        true
    }

    /// Draws one straight-alpha pixel at depth `d` by the sprite rule, for
    /// what is drawn over the finished lot a pixel at a time (a person's
    /// mesh, with [`crate::depth::Depth::point`]): left out if fainter
    /// than [`FAINT`] or farther than what is there, otherwise blended and
    /// its depth written, so a nearer part of the same mesh drawn later
    /// covers it. Returns whether it was drawn.
    pub fn put(&mut self, x: i32, y: i32, rgba: [u8; 4], d: i32) -> bool {
        let [r, g, b, a] = rgba;
        if a < FAINT {
            return false;
        }
        let Some(target) = self.index(x, y) else {
            return false;
        };
        if d > i32::from(self.depth[target]) {
            return false;
        }
        self.write(target, [r, g, b], a, d);
        true
    }

    /// Fills one pixel if `d` passes the depth test.
    pub fn plot(&mut self, x: i32, y: i32, d: i32, rgb: [u8; 3]) {
        if let Some(target) = self.index(x, y)
            && d <= i32::from(self.depth[target])
        {
            self.write(target, rgb, 255, d);
        }
    }

    /// Writes one pixel's color without modifying depth or pick ID, matching
    /// the original's terrain grid drawers (`0x4c37f2`, `0x4c391d`) which
    /// write directly to the color surface.
    pub fn plot_color(&mut self, x: i32, y: i32, rgb: [u8; 3]) {
        if let Some(target) = self.index(x, y) {
            self.color[target] = pack_rgb(rgb);
        }
    }

    /// Darkens what is at (`x`, `y`) by `light`, if it is at depth
    /// `at_least` or farther, keeping its depth and ID: a shadow cast on
    /// what is drawn there (0x4b10c4).
    pub fn shade(&mut self, x: i32, y: i32, at_least: i32, light: Light) {
        if let Some(i) = self.index(x, y)
            && i32::from(self.depth[i]) >= at_least
        {
            self.color[i] = pack_rgb(light.apply(unpack_rgb(self.color[i])));
        }
    }

    /// The image as the original shows it: 16-bit color (5 bits red, 6
    /// green, 5 blue), widened back to 8 bits a channel by repeating the
    /// high bits. The original runs its display in that mode, so a fair
    /// comparison quantizes both sides this way.
    pub fn rgb565(&self) -> Vec<[u8; 3]> {
        self.color
            .iter()
            .map(|&c| quantize565(unpack_rgb(c)))
            .collect()
    }

    /// RGBA bytes, row by row, for a window or an image file.
    pub fn rgba(&self) -> Vec<u8> {
        self.color
            .iter()
            .flat_map(|&c| {
                let [r, g, b] = unpack_rgb(c);
                [r, g, b, 255]
            })
            .collect()
    }
}
