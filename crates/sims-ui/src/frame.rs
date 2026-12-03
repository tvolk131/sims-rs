//! A CPU pixel buffer the interface draws into, so drawing needs no window
//! and `cargo test` can check it.

use sims_formats::bitmap::Image;

/// The original's 32x32x32 5-bit alpha blend table (`0x6e5eac`, built once
/// at `0x49a315`), shared with `sims-render` via `sims-formats`.
#[inline]
fn blend_table() -> &'static [u8; 32_768] {
    sims_formats::blend_table::blend_table()
}

/// A rectangle in pixels. Width and height are never negative.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width: if width < 0 { 0 } else { width },
            height: if height < 0 { 0 } else { height },
        }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x
            && y >= self.y
            && i64::from(x) < i64::from(self.x) + i64::from(self.width)
            && i64::from(y) < i64::from(self.y) + i64::from(self.height)
    }

    /// The same rectangle moved by `dx`, `dy`.
    pub fn offset(self, dx: i32, dy: i32) -> Self {
        Self::new(
            self.x.saturating_add(dx),
            self.y.saturating_add(dy),
            self.width,
            self.height,
        )
    }
}

/// The largest frame side.
pub const MAX_SIDE: u32 = 16384;

/// Packs 8-bit `[r, g, b]` into `0x00RRGGBB` (matching `sims_render::Canvas`
/// and `softbuffer` directly).
#[inline(always)]
pub const fn pack_rgb([r, g, b]: [u8; 3]) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

/// Unpacks `0x00RRGGBB` back into 8-bit `[r, g, b]`.
#[inline(always)]
pub const fn unpack_rgb(pixel: u32) -> [u8; 3] {
    [(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8]
}

/// Maximum number of coalesced clipped write rectangles tracked by a
/// [`Frame`] before marking overflow so callers fall back to full restore.
const MAX_TRACKED_DIRTY_RECTS: usize = 64;

#[derive(Debug, Clone, Default)]
struct DirtyTracker {
    rects: Vec<[i32; 4]>,
    overflow: bool,
}

impl DirtyTracker {
    fn record(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        if self.overflow || x0 >= x1 || y0 >= y1 {
            return;
        }
        // Fast path: already contained inside an existing tracked rect (e.g.
        // the control cluster or bottom strip absorbs almost all HUD writes).
        if self
            .rects
            .iter()
            .any(|r| x0 >= r[0] && y0 >= r[1] && x1 <= r[2] && y1 <= r[3])
        {
            return;
        }
        // Coalesce with the most recent rect when adjacent/nearby and the
        // union adds negligible slack (e.g. per-pixel glyphs and queue icons).
        if let Some(last) = self.rects.last_mut()
            && x0 <= last[2].saturating_add(16)
            && x1 >= last[0].saturating_sub(16)
            && y0 <= last[3].saturating_add(16)
            && y1 >= last[1].saturating_sub(16)
        {
            let ux0 = last[0].min(x0);
            let uy0 = last[1].min(y0);
            let ux1 = last[2].max(x1);
            let uy1 = last[3].max(y1);
            let last_area = i64::from(last[2] - last[0]) * i64::from(last[3] - last[1]);
            let new_area = i64::from(x1 - x0) * i64::from(y1 - y0);
            let union_area = i64::from(ux1 - ux0) * i64::from(uy1 - uy0);
            if union_area <= last_area + new_area + 2048 {
                *last = [ux0, uy0, ux1, uy1];
                return;
            }
        }
        if self.rects.len() < MAX_TRACKED_DIRTY_RECTS {
            self.rects.push([x0, y0, x1, y1]);
        } else {
            self.overflow = true;
            self.rects.clear();
        }
    }

    fn finish(self) -> Option<Vec<[i32; 4]>> {
        (!self.overflow).then_some(self.rects)
    }
}

/// An RGB image, row by row from the top. The buffer always holds exactly
/// `width * height` packed `0x00RRGGBB` pixels.
#[derive(Debug, Clone)]
pub struct Frame {
    width: u32,
    height: u32,
    pixels: Vec<u32>,
    dirty: Option<DirtyTracker>,
}

impl PartialEq for Frame {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width && self.height == other.height && self.pixels == other.pixels
    }
}

impl Eq for Frame {}

impl Frame {
    /// A frame of `width` by `height` filled with `background`. A size
    /// above [`MAX_SIDE`] is clamped to it.
    pub fn new(width: u32, height: u32, background: [u8; 3]) -> Self {
        let (width, height) = (width.min(MAX_SIDE), height.min(MAX_SIDE));
        Self {
            width,
            height,
            pixels: vec![pack_rgb(background); width as usize * height as usize],
            dirty: None,
        }
    }

    /// A zero-copy frame over an existing packed `0x00RRGGBB` buffer, as a
    /// host's `Canvas::color`. The buffer is handed back if its length is not
    /// `width * height` or a side is above [`MAX_SIDE`].
    pub fn from_packed(
        width: u32,
        height: u32,
        pixels: Vec<u32>,
    ) -> std::result::Result<Self, Vec<u32>> {
        if width > MAX_SIDE || height > MAX_SIDE || pixels.len() != width as usize * height as usize
        {
            return Err(pixels);
        }
        Ok(Self {
            width,
            height,
            pixels,
            dirty: None,
        })
    }

    /// Like [`Frame::from_packed`], while recording clipped `[x0, y0, x1, y1]`
    /// (exclusive) bounds of every write made through [`Frame::blend`],
    /// [`Frame::fill`], [`Frame::draw`], and [`Frame::draw_all`].
    pub fn from_packed_tracked(
        width: u32,
        height: u32,
        pixels: Vec<u32>,
    ) -> std::result::Result<Self, Vec<u32>> {
        let mut frame = Self::from_packed(width, height, pixels)?;
        frame.dirty = Some(DirtyTracker {
            rects: Vec::with_capacity(16),
            overflow: false,
        });
        Ok(frame)
    }

    /// A frame from an `[r, g, b]` pixel buffer. The buffer is handed back if
    /// its length is not `width * height` or a side is above [`MAX_SIDE`].
    pub fn from_rgb(
        width: u32,
        height: u32,
        rgb: Vec<[u8; 3]>,
    ) -> std::result::Result<Self, Vec<[u8; 3]>> {
        if width > MAX_SIDE || height > MAX_SIDE || rgb.len() != width as usize * height as usize {
            return Err(rgb);
        }
        Ok(Self {
            width,
            height,
            pixels: rgb.into_iter().map(pack_rgb).collect(),
            dirty: None,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// The packed `0x00RRGGBB` pixels, row by row from the top.
    pub fn packed(&self) -> &[u32] {
        &self.pixels
    }

    /// The packed `0x00RRGGBB` buffer, handed back to the host with zero copy.
    pub fn into_packed(self) -> Vec<u32> {
        self.pixels
    }

    /// Returns the packed buffer together with the tracked clipped write
    /// bounds (`[x0, y0, x1, y1]`, exclusive), or `None` if tracking was not
    /// enabled or overflowed the rect budget.
    pub fn into_packed_and_dirty(self) -> (Vec<u32>, Option<Vec<[i32; 4]>>) {
        (self.pixels, self.dirty.and_then(DirtyTracker::finish))
    }

    /// The pixels unpacked as `[r, g, b]`, row by row from the top.
    pub fn rgb(&self) -> Vec<[u8; 3]> {
        self.pixels.iter().map(|&p| unpack_rgb(p)).collect()
    }

    /// The buffer unpacked as `[r, g, b]`.
    pub fn into_rgb(self) -> Vec<[u8; 3]> {
        self.pixels.into_iter().map(unpack_rgb).collect()
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        (x < self.width && y < self.height).then(|| y as usize * self.width as usize + x as usize)
    }

    pub fn pixel(&self, x: i32, y: i32) -> Option<[u8; 3]> {
        self.index(x, y).map(|i| unpack_rgb(self.pixels[i]))
    }

    /// Blends `rgb` over one pixel with coverage `alpha` (255 opaque),
    /// matching the original's 16-bit 565 alpha blender (`0x4986c6` for
    /// sprites, `0x4999ea` for fonts): `alpha <= 7` is skipped,
    /// `alpha >= 248` copies `rgb` opaquely, and `8..=247` looks up each
    /// 5-bit channel in
    /// [`blend_table`](sims_formats::blend_table::blend_table)
    /// (`0x6e5eac`) and widens `(r5 << 11) | (g5 << 6) | b5` back to
    /// 8-bit RGB.
    pub fn blend(&mut self, x: i32, y: i32, rgb: [u8; 3], alpha: u8) {
        let Some(i) = self.index(x, y) else {
            return;
        };
        if alpha <= 7 {
            return;
        }
        if let Some(dirty) = &mut self.dirty {
            dirty.record(x, y, x + 1, y + 1);
        }
        let pixel = &mut self.pixels[i];
        if alpha >= 248 {
            *pixel = pack_rgb(rgb);
            return;
        }
        let table = blend_table();
        let d = *pixel;
        let a5 = usize::from(alpha >> 3) << 10;
        let r5 = table[a5 | (usize::from(rgb[0] >> 3) << 5) | (((d >> 19) & 31) as usize)];
        let g5 = table[a5 | (usize::from(rgb[1] >> 3) << 5) | (((d >> 11) & 31) as usize)];
        let b5 = table[a5 | (usize::from(rgb[2] >> 3) << 5) | (((d >> 3) & 31) as usize)];
        *pixel = pack_rgb([
            (r5 << 3) | (r5 >> 2),
            (g5 << 3) | (g5 >> 3),
            (b5 << 3) | (b5 >> 2),
        ]);
    }

    /// Fills `rect` (clipped to the frame) with `rgb`.
    pub fn fill(&mut self, rect: Rect, rgb: [u8; 3]) {
        let clip = |start: i32, length: i32, size: u32| {
            let end = i64::from(start) + i64::from(length);
            let size = i64::from(size);
            let (start, end) = (i64::from(start).clamp(0, size), end.min(size));
            start as usize..end.max(start) as usize
        };
        let packed = pack_rgb(rgb);
        let xs = clip(rect.x, rect.width, self.width);
        let ys = clip(rect.y, rect.height, self.height);
        if xs.is_empty() || ys.is_empty() {
            return;
        }
        if let Some(dirty) = &mut self.dirty {
            dirty.record(
                xs.start as i32,
                ys.start as i32,
                xs.end as i32,
                ys.end as i32,
            );
        }
        for y in ys {
            let row = y * self.width as usize;
            self.pixels[row + xs.start..row + xs.end].fill(packed);
        }
    }

    /// Draws the part `source` of `image` with its top-left corner at
    /// `at`, blending by the image's alpha. Parts of `source` outside the
    /// image, and of the target outside the frame, are skipped.
    pub fn draw(&mut self, image: &Image, source: Rect, at: [i32; 2]) {
        // Offsets into `source` that land inside both the image and the
        // frame, worked out in i64 so nothing overflows.
        let range = |start: i32, length: i32, size: u32, target: i32, frame: u32| {
            let (start, target) = (i64::from(start), i64::from(target));
            let low = 0.max(-start).max(-target);
            let high = i64::from(length)
                .min(i64::from(size) - start)
                .min(i64::from(frame) - target);
            low..high.max(low)
        };
        let xs = range(source.x, source.width, image.width, at[0], self.width);
        let ys = range(source.y, source.height, image.height, at[1], self.height);
        if xs.is_empty() || ys.is_empty() {
            return;
        }
        let img_w = image.width as usize;
        let img_h = image.height as usize;
        let expected_bytes = img_w.checked_mul(img_h).and_then(|n| n.checked_mul(4));
        if expected_bytes.is_none_or(|n| image.rgba.len() < n) {
            for sy in ys {
                for sx in xs.clone() {
                    let (ix, iy) = (i64::from(source.x) + sx, i64::from(source.y) + sy);
                    if let Some([r, g, b, a]) = image.pixel(ix as u32, iy as u32) {
                        let (x, y) = (i64::from(at[0]) + sx, i64::from(at[1]) + sy);
                        self.blend(x as i32, y as i32, [r, g, b], a);
                    }
                }
            }
            return;
        }
        let table = blend_table();
        let dst_w = self.width as usize;
        let src_x0 = (i64::from(source.x) + xs.start) as usize;
        let dst_x0 = (i64::from(at[0]) + xs.start) as usize;
        let len = (xs.end - xs.start) as usize;
        if let Some(dirty) = &mut self.dirty {
            let dst_y0 = (i64::from(at[1]) + ys.start) as i32;
            let dst_y1 = (i64::from(at[1]) + ys.end) as i32;
            dirty.record(dst_x0 as i32, dst_y0, (dst_x0 + len) as i32, dst_y1);
        }
        let rgba = &image.rgba;
        for sy in ys {
            let iy = (i64::from(source.y) + sy) as usize;
            let dy = (i64::from(at[1]) + sy) as usize;
            let src_start = (iy * img_w + src_x0) * 4;
            let src_row = &rgba[src_start..src_start + len * 4];
            let dst_start = dy * dst_w + dst_x0;
            let dst_row = &mut self.pixels[dst_start..dst_start + len];
            for (src, dst) in src_row.as_chunks::<4>().0.iter().zip(dst_row.iter_mut()) {
                let a = src[3];
                if a <= 7 {
                    continue;
                }
                if a >= 248 {
                    *dst = pack_rgb([src[0], src[1], src[2]]);
                    continue;
                }
                let d = *dst;
                let a5 = usize::from(a >> 3) << 10;
                let r5 = table[a5 | (usize::from(src[0] >> 3) << 5) | (((d >> 19) & 31) as usize)];
                let g5 = table[a5 | (usize::from(src[1] >> 3) << 5) | (((d >> 11) & 31) as usize)];
                let b5 = table[a5 | (usize::from(src[2] >> 3) << 5) | (((d >> 3) & 31) as usize)];
                *dst = pack_rgb([
                    (r5 << 3) | (r5 >> 2),
                    (g5 << 3) | (g5 >> 3),
                    (b5 << 3) | (b5 >> 2),
                ]);
            }
        }
    }

    /// Draws all of `image` at `at`.
    pub fn draw_all(&mut self, image: &Image, at: [i32; 2]) {
        let size = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
        self.draw(
            image,
            Rect::new(0, 0, size(image.width), size(image.height)),
            at,
        );
    }

    /// The frame with each pixel repeated `scale` times across and down,
    /// for a high-DPI display. A scale of 0 is taken as 1.
    pub fn upscale(&self, scale: u32) -> Self {
        let scale = scale.max(1);
        let mut out = Self::new(
            self.width.saturating_mul(scale),
            self.height.saturating_mul(scale),
            [0; 3],
        );
        for y in 0..out.height {
            for x in 0..out.width {
                out.pixels[(y * out.width + x) as usize] =
                    self.pixels[((y / scale) * self.width + x / scale) as usize];
            }
        }
        out
    }

    /// Each color through the original's 16-bit display (5 bits red, 6
    /// green, 5 blue), widened back by repeating the high bits, as
    /// `sims_render::Canvas::rgb565` does. Comparisons with screenshots of
    /// the original are made on this.
    pub fn quantized(&self) -> Self {
        let q = |p: u32| {
            let [r, g, b] = unpack_rgb(p);
            let (r, g, b) = (r >> 3, g >> 2, b >> 3);
            pack_rgb([
                (r << 3) | (r >> 2),
                (g << 2) | (g >> 4),
                (b << 3) | (b >> 2),
            ])
        };
        Self {
            width: self.width,
            height: self.height,
            pixels: self.pixels.iter().map(|&c| q(c)).collect(),
            dirty: None,
        }
    }

    /// The frame as a PNG file (8-bit RGB, stored without compression).
    /// The same writer as `crates/sims-render/src/png.rs`.
    pub fn png(&self) -> Vec<u8> {
        let mut raw = Vec::with_capacity((self.width as usize * 3 + 1) * self.height as usize);
        for row in self.pixels.chunks(self.width.max(1) as usize) {
            raw.push(0);
            for &p in row {
                raw.extend_from_slice(&unpack_rgb(p));
            }
        }
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut header = Vec::new();
        header.extend(self.width.to_be_bytes());
        header.extend(self.height.to_be_bytes());
        header.extend([8, 2, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &header);
        chunk(&mut out, b"IDAT", &zlib_stored(&raw));
        chunk(&mut out, b"IEND", &[]);
        out
    }
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend(kind);
    out.extend(data);
    let crc = crc32(&out[start..]);
    out.extend(crc.to_be_bytes());
}

fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = data.chunks(65535).collect();
    if blocks.is_empty() {
        out.extend([1, 0, 0, 0xff, 0xff]);
    }
    for (i, block) in blocks.iter().enumerate() {
        out.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        out.extend(len.to_le_bytes());
        out.extend((!len).to_le_bytes());
        out.extend(*block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    out.extend(((b << 16) | a).to_be_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, rgba: &[[u8; 4]]) -> Image {
        Image {
            width,
            height,
            rgba: rgba.iter().flatten().copied().collect(),
        }
    }

    #[test]
    fn draw_clips_and_blends() {
        let mut f = Frame::new(3, 2, [0, 0, 0]);
        let im = image(
            2,
            2,
            &[
                [255, 0, 0, 255],
                [0, 0, 0, 0],
                [0, 255, 0, 128],
                [9, 9, 9, 255],
            ],
        );
        f.draw_all(&im, [2, 0]);
        assert_eq!(f.pixel(2, 0), Some([255, 0, 0]));
        assert_eq!(f.pixel(2, 1), Some([0, 130, 0]));
        // Outside the image or the frame: nothing happens, nothing panics.
        f.draw(&im, Rect::new(-5, -5, 50, 50), [-100, 1000]);
        f.draw(
            &im,
            Rect::new(i32::MAX, i32::MAX, i32::MAX, 2),
            [i32::MAX, i32::MIN],
        );
        f.fill(Rect::new(i32::MAX - 1, 0, i32::MAX, 5), [1, 1, 1]);
        assert_eq!(f.pixel(0, 0), Some([0, 0, 0]));
    }

    #[test]
    fn blend_thresholds_and_565_table_match_original() {
        let mut f = Frame::new(5, 1, [40, 80, 120]);
        // alpha <= 7 is skipped (0x498766, 0x499a7a).
        f.blend(0, 0, [255, 255, 255], 7);
        assert_eq!(f.pixel(0, 0), Some([40, 80, 120]));
        // alpha >= 248 copies rgb opaquely.
        f.blend(1, 0, [11, 22, 33], 248);
        assert_eq!(f.pixel(1, 0), Some([11, 22, 33]));
        // 8..=247 looks up the 32x32x32 table and widens (r5<<11)|(g5<<6)|b5.
        f.fill(Rect::new(2, 0, 3, 1), [0, 0, 0]);
        f.blend(2, 0, [255, 255, 255], 128);
        // a5=16, s5=31, d5=0 -> table entry 16 -> r=132, g=130 (g6=32), b=132.
        assert_eq!(f.pixel(2, 0), Some([132, 130, 132]));
        f.blend(3, 0, [255, 255, 255], 8);
        assert_ne!(f.pixel(3, 0), Some([0, 0, 0]));
        f.blend(4, 0, [255, 255, 255], 247);
        assert_eq!(f.pixel(4, 0), Some([247, 243, 247]));
    }

    #[test]
    fn upscale_quantize_and_png() {
        let mut f = Frame::new(2, 1, [0, 0, 0]);
        f.fill(Rect::new(1, 0, 1, 1), [255, 255, 7]);
        let big = f.upscale(2);
        assert_eq!((big.width(), big.height()), (4, 2));
        assert_eq!(big.pixel(3, 1), Some([255, 255, 7]));
        assert_eq!(f.quantized().pixel(1, 0), Some([255, 255, 0]));
        let png = f.png();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
    }

    #[test]
    fn rect_contains_without_overflow() {
        let r = Rect::new(i32::MAX - 1, 0, 10, 1);
        assert!(r.contains(i32::MAX, 0));
        assert!(!r.contains(0, 0));
        assert_eq!(Rect::new(0, 0, -3, 2).width, 0);
    }

    #[test]
    fn a_buffer_of_the_wrong_length_is_handed_back() {
        assert_eq!(Frame::from_rgb(1, 1, vec![]), Err(vec![]));
        assert_eq!(
            Frame::from_rgb(MAX_SIDE + 1, 0, vec![]),
            Err(Vec::<[u8; 3]>::new())
        );
        let f = Frame::from_rgb(2, 1, vec![[1, 2, 3]; 2]).unwrap();
        assert_eq!(f.pixel(1, 0), Some([1, 2, 3]));
        assert_eq!(f.into_rgb().len(), 2);
    }

    #[test]
    fn tracked_dirty_rects_cover_oversized_images_blends_fills_and_overflow() {
        let base = vec![pack_rgb([30, 60, 90]); 800 * 600];
        let mut f = Frame::from_packed_tracked(800, 600, base.clone()).unwrap();

        // Simulate an oversized 230x182 cluster bitmap at (0, 418) with a
        // translucent pixel at (225, 418) extending beyond the 220px layout
        // width.
        let mut rgba = vec![0u8; 230 * 182 * 4];
        let px = 225 * 4;
        rgba[px..px + 4].copy_from_slice(&[240, 120, 40, 128]);
        let oversized = Image {
            width: 230,
            height: 182,
            rgba,
        };
        f.draw_all(&oversized, [0, 418]);
        // Also exercise `fill` and `blend` outside the cluster rect.
        f.fill(Rect::new(500, 10, 20, 15), [200, 10, 20]);
        f.blend(799, 599, [255, 255, 255], 128);
        // Alpha <= 7 writes nothing and must not panic or corrupt tracking.
        f.blend(400, 300, [255, 0, 0], 7);

        let (pixels, dirty) = f.into_packed_and_dirty();
        let dirty = dirty.expect("bounded writes must not overflow dirty tracking");
        assert!(
            dirty
                .iter()
                .any(|r| r[0] <= 225 && 225 < r[2] && r[1] <= 418 && 418 < r[3]),
            "oversized image pixel (225, 418) must be covered by tracked dirty rects: {dirty:?}"
        );
        // Every pixel that changed relative to `base` must lie inside at least
        // one tracked dirty rect.
        for y in 0..600i32 {
            for x in 0..800i32 {
                let idx = (y as usize) * 800 + (x as usize);
                if pixels[idx] != base[idx] {
                    assert!(
                        dirty
                            .iter()
                            .any(|r| x >= r[0] && x < r[2] && y >= r[1] && y < r[3]),
                        "modified pixel ({x}, {y}) escaped tracked dirty rects: {dirty:?}"
                    );
                }
            }
        }

        // More than MAX_TRACKED_DIRTY_RECTS widely separated writes must signal
        // overflow (`None`) so callers safely fall back to a full restore.
        let mut overflow_frame = Frame::from_packed_tracked(800, 600, base).unwrap();
        for i in 0..=(MAX_TRACKED_DIRTY_RECTS + 4) {
            let x = ((i % 10) * 70) as i32;
            let y = ((i / 10) * 70) as i32;
            overflow_frame.fill(Rect::new(x, y, 4, 4), [10, 20, 30]);
        }
        let (_, overflow_dirty) = overflow_frame.into_packed_and_dirty();
        assert_eq!(overflow_dirty, None);
    }

    #[test]
    #[ignore]
    #[allow(clippy::disallowed_methods)]
    fn bench_frame_draw() {
        let mut f = Frame::new(1024, 768, [40, 80, 120]);
        let mut rgba = vec![0u8; 800 * 120 * 4];
        for (i, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let m = i % 10;
            px[0] = ((i * 7) & 0xff) as u8;
            px[1] = ((i * 13) & 0xff) as u8;
            px[2] = ((i * 29) & 0xff) as u8;
            px[3] = if m < 3 {
                0
            } else if m < 8 {
                255
            } else {
                128
            };
        }
        let img = Image {
            width: 800,
            height: 120,
            rgba,
        };
        f.draw_all(&img, [112, 648]);
        let iters = 200usize;
        let t0 = std::time::Instant::now();
        for _ in 0..iters {
            f.draw_all(&img, [112, 648]);
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;
        println!("BENCH_UI Frame::draw 800x120 mixed-alpha: {ms:.4} ms/call ({iters} calls)");
    }
}
