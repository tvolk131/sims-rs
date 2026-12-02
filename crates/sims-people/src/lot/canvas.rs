//! Drawing targets: the lot canvas, the tracked lot canvas and 5-6-5 packing.

use super::*;

/// The lot renderer's canvas takes people pixel by pixel, by its sprite
/// rule: a depth no farther than what is there wins (ties too), a pixel
/// fainter than its `FAINT` is left out, a soft one blends, and every
/// pixel drawn writes its depth. Depths are cut to whole units toward
/// zero. Channels are modulated with half-up 8-bit rounding before
/// `Canvas::put` stores 8-bit RGB (quantized to 5-6-5 by `rgb565()`).
impl Target for sims_render::Canvas {
    fn size(&self) -> (u32, u32) {
        (self.width as u32, self.height as u32)
    }

    fn passes(&self, x: u32, y: u32, z: f32) -> bool {
        sims_render::Canvas::passes(self, x as i32, y as i32, z as i32)
    }

    fn write(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        self.write_coloured(x, y, z, texel, [shade; 3]);
    }

    fn write_coloured(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: [f32; 3]) {
        // Half-up 8-bit rounding approximates Direct3D 6 modulation without
        // truncating a 1-ULP barycentric shortfall below 1.0 down by a full
        // 5-6-5 step. Textured lot parts are pre-expanded to 5-6-5 once on
        // load by `People::draw`, while untextured meshes (the plumb bob's
        // `white` material at 0x5d452b) stay full 8-bit white.
        let lit = |c: u8, s: f32| (f32::from(c) * s + 0.5).clamp(0.0, 255.0) as u8;
        let [r, g, b, a] = texel;
        self.put(
            x as i32,
            y as i32,
            [lit(r, shade[0]), lit(g, shade[1]), lit(b, shade[2]), a],
            z as i32,
        );
    }

    fn set_id(&mut self, id: Option<u16>) {
        sims_render::Canvas::set_id(self, id);
    }

    fn read(&self, x: u32, y: u32) -> Option<[u8; 3]> {
        let (x, y) = (x as usize, y as usize);
        (x < self.width && y < self.height && y * self.width + x < self.color.len())
            .then(|| self.pixel_rgb(x, y))
    }

    #[inline(always)]
    fn row_index(&self, y: u32) -> usize {
        (y as usize).saturating_mul(self.width)
    }

    #[inline(always)]
    fn passes_at(&self, row: usize, x: u32, y: u32, z: f32) -> bool {
        let xu = x as usize;
        xu < self.width
            && (y as usize) < self.height
            && self
                .depth
                .get(row.saturating_add(xu))
                .is_some_and(|&cur| (z as i32) <= i32::from(cur))
    }

    #[inline(always)]
    fn write_passed_at(&mut self, row: usize, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        let xu = x as usize;
        if xu >= self.width || (y as usize) >= self.height {
            return;
        }
        let [r, g, b, a] = texel;
        // Rust's saturating `f32 as u8` matches `.clamp(0.0, 255.0) as u8` bit-for-bit
        // across all finite, infinite, and NaN inputs without extra clamp instructions.
        self.put_passed_at(
            row.saturating_add(xu),
            [
                (f32::from(r) * shade + 0.5) as u8,
                (f32::from(g) * shade + 0.5) as u8,
                (f32::from(b) * shade + 0.5) as u8,
                a,
            ],
            z as i32,
        );
    }

    #[inline(always)]
    fn write_coloured_passed_at(
        &mut self,
        row: usize,
        x: u32,
        y: u32,
        z: f32,
        texel: [u8; 4],
        shade: [f32; 3],
    ) {
        let xu = x as usize;
        if xu >= self.width || (y as usize) >= self.height {
            return;
        }
        let [r, g, b, a] = texel;
        self.put_passed_at(
            row.saturating_add(xu),
            [
                (f32::from(r) * shade[0] + 0.5) as u8,
                (f32::from(g) * shade[1] + 0.5) as u8,
                (f32::from(b) * shade[2] + 0.5) as u8,
                a,
            ],
            z as i32,
        );
    }
}

/// Wraps a [`sims_render::Canvas`] as a [`Target`], recording the tight
/// bounding rectangle `[x0, y0, x1, y1)` of every pixel actually written
/// between [`Target::set_id`] transitions (one tight rect per drawn Sim and
/// per drawn plumb bob).
pub(super) struct TrackedLotCanvas<'a> {
    pub(super) canvas: &'a mut sims_render::Canvas,
    rects: &'a mut Vec<sims_render::canvas::Rect>,
    min_x: i32,
    min_y: i32,
    max_x: i32,
    max_y: i32,
    has_pixels: bool,
}

impl<'a> TrackedLotCanvas<'a> {
    pub(super) fn new(
        canvas: &'a mut sims_render::Canvas,
        rects: &'a mut Vec<sims_render::canvas::Rect>,
    ) -> Self {
        rects.clear();
        Self {
            canvas,
            rects,
            min_x: i32::MAX,
            min_y: i32::MAX,
            max_x: i32::MIN,
            max_y: i32::MIN,
            has_pixels: false,
        }
    }

    #[inline(always)]
    fn expand(&mut self, x: i32, y: i32) {
        if self.has_pixels {
            self.min_x = self.min_x.min(x);
            self.min_y = self.min_y.min(y);
            self.max_x = self.max_x.max(x);
            self.max_y = self.max_y.max(y);
        } else {
            self.min_x = x;
            self.min_y = y;
            self.max_x = x;
            self.max_y = y;
            self.has_pixels = true;
        }
    }

    #[inline]
    pub(super) fn flush(&mut self) {
        if self.has_pixels {
            self.rects.push([
                self.min_x,
                self.min_y,
                self.max_x.saturating_add(1),
                self.max_y.saturating_add(1),
            ]);
            self.has_pixels = false;
        }
    }
}

impl Target for TrackedLotCanvas<'_> {
    fn size(&self) -> (u32, u32) {
        (self.canvas.width as u32, self.canvas.height as u32)
    }

    fn passes(&self, x: u32, y: u32, z: f32) -> bool {
        sims_render::Canvas::passes(self.canvas, x as i32, y as i32, z as i32)
    }

    fn write(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        self.write_coloured(x, y, z, texel, [shade; 3]);
    }

    fn write_coloured(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: [f32; 3]) {
        let lit = |c: u8, s: f32| (f32::from(c) * s + 0.5).clamp(0.0, 255.0) as u8;
        let [r, g, b, a] = texel;
        if self.canvas.put(
            x as i32,
            y as i32,
            [lit(r, shade[0]), lit(g, shade[1]), lit(b, shade[2]), a],
            z as i32,
        ) {
            self.expand(x as i32, y as i32);
        }
    }

    fn set_id(&mut self, id: Option<u16>) {
        self.flush();
        sims_render::Canvas::set_id(self.canvas, id);
    }

    fn read(&self, x: u32, y: u32) -> Option<[u8; 3]> {
        Target::read(&*self.canvas, x, y)
    }

    #[inline(always)]
    fn row_index(&self, y: u32) -> usize {
        (y as usize).saturating_mul(self.canvas.width)
    }

    #[inline(always)]
    fn passes_at(&self, row: usize, x: u32, y: u32, z: f32) -> bool {
        let xu = x as usize;
        xu < self.canvas.width
            && (y as usize) < self.canvas.height
            && self
                .canvas
                .depth
                .get(row.saturating_add(xu))
                .is_some_and(|&cur| (z as i32) <= i32::from(cur))
    }

    #[inline(always)]
    fn write_passed_at(&mut self, row: usize, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        let xu = x as usize;
        if xu >= self.canvas.width || (y as usize) >= self.canvas.height {
            return;
        }
        let [r, g, b, a] = texel;
        if self.canvas.put_passed_at(
            row.saturating_add(xu),
            [
                (f32::from(r) * shade + 0.5) as u8,
                (f32::from(g) * shade + 0.5) as u8,
                (f32::from(b) * shade + 0.5) as u8,
                a,
            ],
            z as i32,
        ) {
            self.expand(x as i32, y as i32);
        }
    }

    #[inline(always)]
    fn write_coloured_passed_at(
        &mut self,
        row: usize,
        x: u32,
        y: u32,
        z: f32,
        texel: [u8; 4],
        shade: [f32; 3],
    ) {
        let xu = x as usize;
        if xu >= self.canvas.width || (y as usize) >= self.canvas.height {
            return;
        }
        let [r, g, b, a] = texel;
        if self.canvas.put_passed_at(
            row.saturating_add(xu),
            [
                (f32::from(r) * shade[0] + 0.5) as u8,
                (f32::from(g) * shade[1] + 0.5) as u8,
                (f32::from(b) * shade[2] + 0.5) as u8,
                a,
            ],
            z as i32,
        ) {
            self.expand(x as i32, y as i32);
        }
    }
}

/// Packs a texel's RGB channels to 16-bit 5-6-5 by truncation (verified in
/// `Sims.exe`'s texture surface upload at `0x5ca0d3` / `0x5ca1f8` for
/// indexed 8-bit skins and `0x5ca55f` for 24-bit BMPs → `0x5ca635` →
/// `0x49f0ae`) and expands them back to 8-bit unorm by MSB bit-replication
/// (`(r5 << 3) | (r5 >> 2)`, `(g6 << 2) | (g6 >> 4)`,
/// `(b5 << 3) | (b5 >> 2)`). Direct3D 6's internal 5-6-5-to-8-bit expansion
/// before `D3DTOP_MODULATE` lives inside Direct3D's rasterizer, not
/// `Sims.exe`; MSB bit-replication is a standard unorm5/unorm6 expansion
/// mapping maximum 5-6-5 white `(31, 63, 31)` to `[255, 255, 255]` (and
/// differing by at most 1 from rounded normalization on some low/mid codes).
fn expand_565([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    let r5 = r >> 3;
    let g6 = g >> 2;
    let b5 = b >> 3;
    [
        (r5 << 3) | (r5 >> 2),
        (g6 << 2) | (g6 >> 4),
        (b5 << 3) | (b5 >> 2),
        a,
    ]
}

/// Target adapter used by offscreen portrait/preview callers that draw raw
/// 8-bit `Body` textures with 5-6-5 quantization: quantizes each sampled texel
/// to 5-6-5 and expands it by MSB bit-replication without mutating the shared
/// 8-bit `Body` textures. ([`People::draw`] pre-expands textured lot parts once
/// on load via [`Texture::expanded_565`] instead of wrapping writes.)
pub(crate) struct Packed565<'a, T: ?Sized>(pub(crate) &'a mut T);

impl<T: Target + ?Sized> Target for Packed565<'_, T> {
    fn size(&self) -> (u32, u32) {
        self.0.size()
    }

    fn passes(&self, x: u32, y: u32, z: f32) -> bool {
        self.0.passes(x, y, z)
    }

    fn write(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        self.0.write(x, y, z, expand_565(texel), shade);
    }

    fn write_coloured(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: [f32; 3]) {
        self.0.write_coloured(x, y, z, expand_565(texel), shade);
    }

    fn set_id(&mut self, id: Option<u16>) {
        self.0.set_id(id);
    }

    fn read(&self, x: u32, y: u32) -> Option<[u8; 3]> {
        self.0.read(x, y)
    }

    #[inline]
    fn row_index(&self, y: u32) -> usize {
        self.0.row_index(y)
    }

    #[inline]
    fn passes_at(&self, row: usize, x: u32, y: u32, z: f32) -> bool {
        self.0.passes_at(row, x, y, z)
    }

    #[inline]
    fn write_passed_at(&mut self, row: usize, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        self.0
            .write_passed_at(row, x, y, z, expand_565(texel), shade);
    }

    #[inline]
    fn write_coloured_passed_at(
        &mut self,
        row: usize,
        x: u32,
        y: u32,
        z: f32,
        texel: [u8; 4],
        shade: [f32; 3],
    ) {
        self.0
            .write_coloured_passed_at(row, x, y, z, expand_565(texel), shade);
    }
}
