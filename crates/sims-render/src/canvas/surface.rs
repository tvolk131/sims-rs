//! A canvas's pixel storage: making and clearing it, snapshots and restores,
//! row bands, the ID pen and the censor depth.

use super::*;

impl Canvas {
    pub fn new(width: usize, height: usize, background: [u8; 3]) -> Self {
        Self {
            width,
            height,
            color: vec![pack_rgb(background); width * height],
            depth: vec![EMPTY_DEPTH; width * height],
            ids: vec![ID_NONE; width * height],
            censor_depth: None,
            pen: ID_NONE,
            rects: std::collections::BTreeMap::new(),
        }
    }

    /// Unpacks the RGB color of pixel `(x, y)`.
    #[inline]
    pub fn pixel_rgb(&self, x: usize, y: usize) -> [u8; 3] {
        unpack_rgb(self.color[y * self.width + x])
    }

    /// Packs and writes the RGB color of pixel `(x, y)`.
    #[inline]
    pub fn set_pixel_rgb(&mut self, x: usize, y: usize, rgb: [u8; 3]) {
        self.color[y * self.width + x] = pack_rgb(rgb);
    }

    /// Unpacks all pixels into `[r, g, b]` triples.
    pub fn color_rgb(&self) -> Vec<[u8; 3]> {
        self.color.iter().map(|&c| unpack_rgb(c)).collect()
    }

    /// Clears to `background`, empty depth and no IDs, keeping the size,
    /// and puts the pen down (no ID).
    pub fn clear(&mut self, background: [u8; 3]) {
        self.color.fill(pack_rgb(background));
        self.depth.fill(EMPTY_DEPTH);
        self.ids.fill(ID_NONE);
        self.censor_depth = None;
        self.pen = ID_NONE;
        self.rects.clear();
    }

    /// Whether `color`, `depth`, and `ids` each hold at least `width * height`
    /// entries.
    pub(crate) fn has_pixel_storage(&self) -> bool {
        self.width.checked_mul(self.height).is_some_and(|pixels| {
            self.color.len() >= pixels && self.depth.len() >= pixels && self.ids.len() >= pixels
        })
    }

    /// Snapshots `other`'s logical `width * height` surface (`color`, `depth`,
    /// `ids`, `pen`, `rects`) into `self`, reusing backing allocations when
    /// possible. Caller must ensure `other.has_pixel_storage()`.
    pub(crate) fn snapshot_pixels_from(&mut self, other: &Canvas) {
        let pixels = other.width * other.height;
        self.width = other.width;
        self.height = other.height;
        self.color.clear();
        self.color.extend_from_slice(&other.color[..pixels]);
        self.depth.clear();
        self.depth.extend_from_slice(&other.depth[..pixels]);
        self.ids.clear();
        self.ids.extend_from_slice(&other.ids[..pixels]);
        self.pen = other.pen;
        self.rects.clone_from(&other.rects);
    }

    /// Restores a cached `width * height` snapshot from `other` into `self`,
    /// preserving any caller-supplied extra trailing elements in `color`,
    /// `depth`, and `ids` and clearing them identically to [`Canvas::clear`].
    /// Like [`Canvas::clear`], it stops any censor depth tracking.
    /// Caller must ensure `self.width == other.width`,
    /// `self.height == other.height`, and `self.has_pixel_storage()`.
    pub(crate) fn restore_pixels_from(&mut self, other: &Canvas, background: [u8; 3]) {
        let pixels = other.width * other.height;
        debug_assert_eq!(self.width, other.width);
        debug_assert_eq!(self.height, other.height);
        debug_assert_eq!(other.color.len(), pixels);
        debug_assert_eq!(other.depth.len(), pixels);
        debug_assert_eq!(other.ids.len(), pixels);
        self.color[..pixels].copy_from_slice(&other.color);
        if self.color.len() > pixels {
            self.color[pixels..].fill(pack_rgb(background));
        }
        self.depth[..pixels].copy_from_slice(&other.depth);
        if self.depth.len() > pixels {
            self.depth[pixels..].fill(EMPTY_DEPTH);
        }
        self.ids[..pixels].copy_from_slice(&other.ids);
        if self.ids.len() > pixels {
            self.ids[pixels..].fill(ID_NONE);
        }
        self.censor_depth = None;
        self.pen = other.pen;
        self.rects.clone_from(&other.rects);
    }

    /// Restores only the clamped sub-rectangles `full_rects` (across `color`,
    /// `depth`, and `ids`) and `color_only_rects` (across `color` only) from
    /// `other` into `self`, plus `pen`, `rects`, and any trailing pixels past
    /// `width * height`, stopping any censor depth tracking.
    ///
    /// Falls back to [`Canvas::restore_pixels_from`] if the summed restore
    /// byte-weighted area reaches at least half of a full-canvas restore so
    /// wide dirty sets remain a single linear copy.
    pub(crate) fn restore_rects_from(
        &mut self,
        other: &Canvas,
        full_rects: &[[i32; 4]],
        color_only_rects: &[[i32; 4]],
        background: [u8; 3],
    ) {
        let pixels = other.width * other.height;
        debug_assert_eq!(self.width, other.width);
        debug_assert_eq!(self.height, other.height);
        debug_assert_eq!(other.color.len(), pixels);
        debug_assert_eq!(other.depth.len(), pixels);
        debug_assert_eq!(other.ids.len(), pixels);

        let w = i32::try_from(self.width).unwrap_or(i32::MAX);
        let h = i32::try_from(self.height).unwrap_or(i32::MAX);
        // Full pixel = 8 bytes (color 4 + depth 2 + ids 2); color-only = 4 bytes.
        let half_full_units = pixels;
        let mut units = 0usize;
        for &[x0, y0, x1, y1] in full_rects {
            let cx0 = x0.clamp(0, w);
            let cy0 = y0.clamp(0, h);
            let cx1 = x1.clamp(cx0, w);
            let cy1 = y1.clamp(cy0, h);
            let area = ((cx1 - cx0) as usize).saturating_mul((cy1 - cy0) as usize);
            units = units.saturating_add(area.saturating_mul(2));
            if units >= half_full_units {
                self.restore_pixels_from(other, background);
                return;
            }
        }
        for &[x0, y0, x1, y1] in color_only_rects {
            let cx0 = x0.clamp(0, w);
            let cy0 = y0.clamp(0, h);
            let cx1 = x1.clamp(cx0, w);
            let cy1 = y1.clamp(cy0, h);
            let area = ((cx1 - cx0) as usize).saturating_mul((cy1 - cy0) as usize);
            units = units.saturating_add(area);
            if units >= half_full_units {
                self.restore_pixels_from(other, background);
                return;
            }
        }

        let width = self.width;
        for &[x0, y0, x1, y1] in full_rects {
            let cx0 = x0.clamp(0, w) as usize;
            let cy0 = y0.clamp(0, h) as usize;
            let cx1 = x1.clamp(cx0 as i32, w) as usize;
            let cy1 = y1.clamp(cy0 as i32, h) as usize;
            if cx0 >= cx1 || cy0 >= cy1 {
                continue;
            }
            for py in cy0..cy1 {
                let start = py * width + cx0;
                let end = py * width + cx1;
                self.color[start..end].copy_from_slice(&other.color[start..end]);
                self.depth[start..end].copy_from_slice(&other.depth[start..end]);
                self.ids[start..end].copy_from_slice(&other.ids[start..end]);
            }
        }
        for &[x0, y0, x1, y1] in color_only_rects {
            let cx0 = x0.clamp(0, w) as usize;
            let cy0 = y0.clamp(0, h) as usize;
            let cx1 = x1.clamp(cx0 as i32, w) as usize;
            let cy1 = y1.clamp(cy0 as i32, h) as usize;
            if cx0 >= cx1 || cy0 >= cy1 {
                continue;
            }
            for py in cy0..cy1 {
                let start = py * width + cx0;
                let end = py * width + cx1;
                self.color[start..end].copy_from_slice(&other.color[start..end]);
            }
        }

        if self.color.len() > pixels {
            self.color[pixels..].fill(pack_rgb(background));
        }
        if self.depth.len() > pixels {
            self.depth[pixels..].fill(EMPTY_DEPTH);
        }
        if self.ids.len() > pixels {
            self.ids[pixels..].fill(ID_NONE);
        }
        self.censor_depth = None;
        self.pen = other.pen;
        self.rects.clone_from(&other.rects);
    }

    #[inline]
    pub(super) fn record_rect(&mut self, x: i32, y: i32, width: usize, height: usize) {
        if let Some(id) = decode_id(self.pen) {
            self.record_rect_for(id, x, y, width, height);
        }
    }

    #[inline]
    pub(crate) fn record_rect_for(&mut self, id: u16, x: i32, y: i32, width: usize, height: usize) {
        let side = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
        let rect = [
            x,
            y,
            x.saturating_add(side(width)),
            y.saturating_add(side(height)),
        ];
        self.rects
            .entry(id)
            .and_modify(|r| {
                *r = [
                    r[0].min(rect[0]),
                    r[1].min(rect[1]),
                    r[2].max(rect[2]),
                    r[3].max(rect[3]),
                ]
            })
            .or_insert(rect);
    }

    /// Splits this canvas into up to `num_bands` disjoint horizontal row bands
    /// covering all fully-backed rows (`0..backed_rows`, which equals
    /// `0..self.height` whenever `self.has_pixel_storage()` holds) for safe
    /// parallel rasterization.
    pub(crate) fn split_bands(&mut self, num_bands: usize) -> Vec<CanvasBand<'_>> {
        if self.width == 0 || self.height == 0 {
            return Vec::new();
        }
        let min_len = self.color.len().min(self.depth.len()).min(self.ids.len());
        let backed_rows = (min_len / self.width).min(self.height);
        if backed_rows == 0 {
            return Vec::new();
        }
        let pixels = backed_rows * self.width;
        let bands = num_bands.clamp(1, backed_rows);
        let band_rows = backed_rows.div_ceil(bands);
        let band_pixels = band_rows * self.width;
        let width = self.width;
        let height = self.height;
        let color = &mut self.color[..pixels];
        let depth = &mut self.depth[..pixels];
        let ids = &mut self.ids[..pixels];
        let mut censor_chunks = self
            .censor_depth
            .as_deref_mut()
            .filter(|m| m.len() >= pixels)
            .map(|m| m[..pixels].chunks_mut(band_pixels));
        color
            .chunks_mut(band_pixels)
            .zip(depth.chunks_mut(band_pixels))
            .zip(ids.chunks_mut(band_pixels))
            .enumerate()
            .map(|(i, ((c, d), id))| {
                let y0 = i * band_rows;
                let rows = c.len() / width;
                let censor_depth = censor_chunks.as_mut().and_then(Iterator::next);
                CanvasBand {
                    width,
                    height,
                    y0,
                    y1: y0 + rows,
                    x_lo: 0,
                    x_hi: width,
                    color: c,
                    depth: d,
                    ids: id,
                    censor_depth,
                }
            })
            .collect()
    }

    /// If a manually truncated canvas ends with a partial backed row
    /// (`0 < min_len % width < width`), stages that row into a 1-row
    /// [`CanvasBand`], invokes `f`, and copies the backed prefix back.
    /// No-op for normally allocated canvases (`self.has_pixel_storage()`).
    pub(crate) fn rasterize_partial_tail_row(&mut self, f: impl FnOnce(&mut CanvasBand<'_>)) {
        if self.width == 0 || self.height == 0 || self.has_pixel_storage() {
            return;
        }
        let min_len = self.color.len().min(self.depth.len()).min(self.ids.len());
        let partial_y = min_len / self.width;
        let partial_cols = min_len % self.width;
        if partial_cols == 0 || partial_y >= self.height {
            return;
        }
        let row_start = partial_y * self.width;
        let mut color = vec![0u32; self.width];
        let mut depth = vec![EMPTY_DEPTH; self.width];
        let mut ids = vec![ID_NONE; self.width];
        let mut censor_row = self
            .censor_depth
            .as_deref()
            .filter(|m| m.len() >= min_len)
            .map(|m| {
                let mut row = vec![EMPTY_DEPTH; self.width];
                row[..partial_cols].copy_from_slice(&m[row_start..min_len]);
                row
            });
        color[..partial_cols].copy_from_slice(&self.color[row_start..min_len]);
        depth[..partial_cols].copy_from_slice(&self.depth[row_start..min_len]);
        ids[..partial_cols].copy_from_slice(&self.ids[row_start..min_len]);
        let mut band = CanvasBand {
            width: self.width,
            height: self.height,
            y0: partial_y,
            y1: partial_y + 1,
            x_lo: 0,
            x_hi: self.width,
            color: &mut color,
            depth: &mut depth,
            ids: &mut ids,
            censor_depth: censor_row.as_deref_mut(),
        };
        f(&mut band);
        self.color[row_start..min_len].copy_from_slice(&color[..partial_cols]);
        self.depth[row_start..min_len].copy_from_slice(&depth[..partial_cols]);
        self.ids[row_start..min_len].copy_from_slice(&ids[..partial_cols]);
        if let (Some(dst), Some(src)) = (self.censor_depth.as_deref_mut(), censor_row.as_deref()) {
            dst[row_start..min_len].copy_from_slice(&src[..partial_cols]);
        }
    }

    /// Clamps `rect` to this canvas, returning `[x0, y0, x1, y1]` as
    /// `usize` with `x0 <= x1 <= width` and `y0 <= y1 <= height`.
    pub(crate) fn clamp_rect(&self, [x0, y0, x1, y1]: Rect) -> [usize; 4] {
        let clamp = |v: i32, limit: usize| usize::try_from(v.max(0)).unwrap_or(0).min(limit);
        let cx0 = clamp(x0, self.width);
        let cy0 = clamp(y0, self.height);
        [
            cx0,
            cy0,
            clamp(x1, self.width).max(cx0),
            clamp(y1, self.height).max(cy0),
        ]
    }

    /// Splits the rows of `rect` (clamped to the canvas) into up to
    /// `num_bands` disjoint row bands whose column window is the rect's
    /// columns, so rasterizing every command into them draws exactly the
    /// pixels inside `rect` as a whole-canvas rasterization would.
    /// Caller must ensure `self.has_pixel_storage()`.
    pub(crate) fn split_bands_in(&mut self, rect: Rect, num_bands: usize) -> Vec<CanvasBand<'_>> {
        let [x0, y0, x1, y1] = self.clamp_rect(rect);
        if x0 >= x1 || y0 >= y1 {
            return Vec::new();
        }
        let width = self.width;
        let height = self.height;
        let rows = y1 - y0;
        let bands = num_bands.clamp(1, rows);
        let band_rows = rows.div_ceil(bands);
        let band_pixels = band_rows * width;
        let range = y0 * width..y1 * width;
        let color = &mut self.color[range.clone()];
        let depth = &mut self.depth[range.clone()];
        let ids = &mut self.ids[range.clone()];
        let mut censor_chunks = self
            .censor_depth
            .as_deref_mut()
            .filter(|m| m.len() >= range.end)
            .map(|m| m[range].chunks_mut(band_pixels));
        color
            .chunks_mut(band_pixels)
            .zip(depth.chunks_mut(band_pixels))
            .zip(ids.chunks_mut(band_pixels))
            .enumerate()
            .map(|(i, ((c, d), id))| {
                let band_y0 = y0 + i * band_rows;
                CanvasBand {
                    width,
                    height,
                    y0: band_y0,
                    y1: band_y0 + c.len() / width,
                    x_lo: x0,
                    x_hi: x1,
                    color: c,
                    depth: d,
                    ids: id,
                    censor_depth: censor_chunks.as_mut().and_then(Iterator::next),
                }
            })
            .collect()
    }

    /// Clears the pixels of `rect` (clamped to the canvas) as
    /// [`Canvas::clear`] clears every pixel: `background`, empty depth and no
    /// IDs. Caller must ensure `self.has_pixel_storage()`.
    pub(crate) fn clear_rect(&mut self, rect: Rect, background: [u8; 3]) {
        let [x0, y0, x1, y1] = self.clamp_rect(rect);
        if x0 >= x1 {
            return;
        }
        let packed = pack_rgb(background);
        for y in y0..y1 {
            let (color, depth, ids) = self.row_slices_mut(y, x0, x1);
            color.fill(packed);
            depth.fill(EMPTY_DEPTH);
            ids.fill(ID_NONE);
        }
    }

    /// Moves the `width * height` pixels (`color`, `depth`, `ids`) by
    /// `[dx, dy]` in place: afterwards pixel `(x, y)` holds what
    /// `(x - dx, y - dy)` held wherever that lies on the canvas. Pixels it
    /// does not cover keep stale values for the caller to repaint. Leaves
    /// `pen`, `rects` and the censor depth alone. Caller must ensure
    /// `self.has_pixel_storage()`.
    pub(crate) fn scroll_pixels(&mut self, [dx, dy]: [i32; 2]) {
        let (w, h) = (self.width, self.height);
        let (Ok(adx), Ok(ady)) = (
            usize::try_from(dx.unsigned_abs()),
            usize::try_from(dy.unsigned_abs()),
        ) else {
            return;
        };
        if adx >= w || ady >= h || (adx == 0 && ady == 0) {
            return;
        }
        let len = w - adx;
        let (src_x, dst_x) = if dx >= 0 { (0, adx) } else { (adx, 0) };
        let mut shift_row = |y: usize| {
            let src_y = if dy >= 0 { y - ady } else { y + ady };
            let src = src_y * w + src_x..src_y * w + src_x + len;
            let dst = y * w + dst_x;
            self.color.copy_within(src.clone(), dst);
            self.depth.copy_within(src.clone(), dst);
            self.ids.copy_within(src, dst);
        };
        // Visit rows so no source row is overwritten before it is read.
        if dy > 0 {
            (ady..h).rev().for_each(&mut shift_row);
        } else {
            (0..h - ady).for_each(&mut shift_row);
        }
    }

    /// Forgets what was drawn as [`Canvas::clear`] does (the recorded
    /// rectangles, the pen and the censor depth) without touching pixels.
    pub(crate) fn reset_drawn(&mut self) {
        self.censor_depth = None;
        self.pen = ID_NONE;
        self.rects.clear();
    }

    /// Mutable row slices for `(color, depth, ids)` on row `y`, columns `x0..x1`.
    /// Caller must ensure `y < self.height`, `x0 <= x1 <= self.width`, and
    /// `self.has_pixel_storage()`.
    #[inline]
    pub(crate) fn row_slices_mut(
        &mut self,
        y: usize,
        x0: usize,
        x1: usize,
    ) -> (&mut [u32], &mut [u16], &mut [u16]) {
        let start = y * self.width + x0;
        let end = y * self.width + x1;
        (
            &mut self.color[start..end],
            &mut self.depth[start..end],
            &mut self.ids[start..end],
        )
    }

    /// Sets the ID the pixels drawn from now on take, until it is set
    /// again: an object's or a person's object ID, or None for what is
    /// nobody's (terrain, floors, walls). See [the module
    /// docs](super#which-object-drew-a-pixel).
    pub fn set_id(&mut self, id: Option<u16>) {
        self.pen = encode_id(id);
    }

    /// The ID of the object or person that drew the pixel at (`x`, `y`)
    /// last, if any did and the pixel is on the canvas: what a click there
    /// hit.
    pub fn id_at(&self, x: i32, y: i32) -> Option<u16> {
        self.ids.get(self.index(x, y)?).copied().and_then(decode_id)
    }

    /// Starts tracking a shadow software depth buffer seeded from `base_depth`
    /// (the static lot's depth) for full-view censoring (`0x4a94ab` ->
    /// `0x4aa1d7` -> `0x4a8e6c` -> `0x4ac301`). Depth-writing moving 2D
    /// sprites and headline sprites update this shadow buffer against its own
    /// depth (independent of 3D mesh depth), while color-only draws (such as
    /// kind-7 headline pictures and legacy color-only sprites) leave it
    /// untouched.
    pub fn begin_censor_depth_tracking(&mut self, base_depth: &[u16]) {
        self.begin_censor_depth_tracking_in(Vec::new(), base_depth);
    }

    /// [`Canvas::begin_censor_depth_tracking`] in `buf`, whose allocation
    /// is reused: a caller that tracks every frame hands back the buffer
    /// [`Canvas::take_censor_depth`] gave it.
    pub fn begin_censor_depth_tracking_in(&mut self, mut buf: Vec<u16>, base_depth: &[u16]) {
        let len = self.depth.len();
        let copy = len.min(base_depth.len());
        buf.clear();
        buf.extend_from_slice(&base_depth[..copy]);
        buf.resize(len, EMPTY_DEPTH);
        self.censor_depth = Some(buf);
    }

    /// Stops tracking the censor shadow depth buffer and returns it if active.
    pub fn take_censor_depth(&mut self) -> Option<Vec<u16>> {
        self.censor_depth.take()
    }

    /// Updates pixel `idx` in the censor shadow depth buffer when tracking is
    /// active and `depth <= censor_depth[idx] + slack`.
    #[inline]
    pub(crate) fn note_censor_depth(&mut self, idx: usize, depth: i32, slack: i32) {
        if let Some(cd) = self.censor_depth.as_deref_mut()
            && let Some(slot) = cd.get_mut(idx)
            && depth <= i32::from(*slot).saturating_add(slack)
        {
            *slot = clamp_depth(depth);
        }
    }

    /// The IDs of every pixel as they are now ([`Ids`]).
    pub fn ids(&self) -> Ids {
        let mut ids = Ids::default();
        ids.take(self);
        ids
    }

    /// The rectangle the images drawn under `id` cover, each whole, drawn
    /// pixels or not and on the canvas or not, since the canvas was
    /// cleared: what the original keeps as an object's drawn rectangles
    /// (object +0x160 and +0x170, 0x438f71).
    pub fn drawn(&self, id: u16) -> Option<Rect> {
        self.rects.get(&id).copied()
    }
}
