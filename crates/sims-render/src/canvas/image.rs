//! Decoded sprite frames: building an `Image` from a frame, and the opaque runs
//! (`RowSpans`) that blitters use to skip transparent margins.

use super::*;

impl RowSpans {
    /// Precomputes active runs where `alpha >= min_alpha`, marking runs where
    /// every pixel has `alpha >= opaque_alpha` as `all_opaque`.
    pub(crate) fn compute(image: &Image, min_alpha: u8, opaque_alpha: u8) -> Self {
        let width = image.width;
        let height = image.height;
        let valid =
            width.checked_mul(height).and_then(|n| n.checked_mul(4)) == Some(image.rgba.len());
        if !valid || width == 0 || height == 0 || width > u32::MAX as usize {
            return Self {
                width,
                height,
                runs: Vec::new(),
                row_offsets: vec![0; height.saturating_add(1)],
            };
        }
        let mut runs = Vec::with_capacity(height);
        let mut row_offsets = Vec::with_capacity(height + 1);
        row_offsets.push(0);
        for iy in 0..height {
            let row = &image.rgba[iy * width * 4..(iy + 1) * width * 4];
            let pixels = row.as_chunks::<4>().0;
            let mut x = 0usize;
            while x < width {
                while x < width && pixels[x][3] < min_alpha {
                    x += 1;
                }
                if x >= width {
                    break;
                }
                let start = x;
                let mut all_opaque = true;
                while x < width && pixels[x][3] >= min_alpha {
                    if pixels[x][3] < opaque_alpha {
                        all_opaque = false;
                    }
                    x += 1;
                }
                runs.push(RowSpan {
                    start: start as u32,
                    end: x as u32,
                    all_opaque,
                });
            }
            row_offsets.push(runs.len() as u32);
        }
        Self {
            width,
            height,
            runs,
            row_offsets,
        }
    }

    /// Active spans for standard sprites (`alpha >= FAINT`, opaque at `255`).
    pub(crate) fn for_sprite(image: &Image) -> Self {
        Self::compute(image, FAINT, 255)
    }

    /// Active spans for pond/water overlays (`alpha >= 8`, opaque at `248`).
    pub(crate) fn for_water(image: &Image) -> Self {
        Self::compute(image, 8, 248)
    }

    #[inline]
    pub(crate) fn row(&self, iy: usize) -> &[RowSpan] {
        let start = self.row_offsets[iy] as usize;
        let end = self.row_offsets[iy + 1] as usize;
        &self.runs[start..end]
    }

    #[inline]
    pub(crate) fn row_bounds(&self, iy: usize) -> Option<(usize, usize)> {
        let row = self.row(iy);
        let first = row.first()?;
        let last = row.last()?;
        Some((first.start as usize, last.end as usize))
    }
}

impl Image {
    /// An image with nothing drawn.
    pub fn empty() -> Self {
        Self {
            width: 0,
            height: 0,
            rgba: Vec::new(),
            depth: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// The alpha of a pixel.
    pub fn alpha(&self, x: usize, y: usize) -> u8 {
        self.rgba[(y * self.width + x) * 4 + 3]
    }

    /// This image with each pixel's alpha scaled by `mask`'s alpha. The
    /// two must be the same size; the original's wall shapes and wall
    /// patterns always are, except on an edge-on diagonal's strip (see
    /// [`Image::masked_top_left`]).
    pub fn masked(&self, mask: &Image) -> Option<Self> {
        if (self.width, self.height) != (mask.width, mask.height) {
            return None;
        }
        self.masked_top_left(mask)
    }

    /// This image masked by a mask at least as large, lined up at their
    /// top-left corners, as the original draws the strip on an edge-on
    /// diagonal: pattern 252 in shape 9, whose edge-on frame is taller.
    /// The blit starts both at their first row (0x4c76d1, 0x4c7fdb), and
    /// the mask's transparent first rows hide the pattern's, as House02's
    /// screenshots show at every zoom. Only this image's rectangle is
    /// drawn, so the mask's rows below it are left out. `None` when the
    /// mask is smaller or either image's pixels do not fill its size.
    pub fn masked_top_left(&self, mask: &Image) -> Option<Self> {
        // A size too large to count gives none rather than overflowing.
        let fills = |image: &Image| {
            image
                .width
                .checked_mul(image.height)
                .and_then(|n| n.checked_mul(4))
                == Some(image.rgba.len())
        };
        if mask.width < self.width || mask.height < self.height || !fills(self) || !fills(mask) {
            return None;
        }
        let mut rgba = self.rgba.clone();
        if !self.is_empty() {
            for (y, row) in rgba.chunks_exact_mut(self.width * 4).enumerate() {
                let start = y * mask.width * 4;
                let mask_row = &mask.rgba[start..start + self.width * 4];
                for (p, m) in row
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(mask_row.as_chunks::<4>().0)
                {
                    p[3] = ((u16::from(p[3]) * u16::from(m[3])) / 255) as u8;
                }
            }
        }
        Some(Self {
            rgba,
            ..self.clone()
        })
    }
}

impl From<sims_formats::sprite::Frame> for Image {
    fn from(frame: sims_formats::sprite::Frame) -> Self {
        // Flags bit 1 (value 2) says the frame has a depth channel: an SPR2
        // frame's own, or an SPR# frame's depth companion.
        let depth = (frame.flags & 2 != 0 && !frame.depth.is_empty()).then_some(frame.depth);
        Self {
            width: frame.width as usize,
            height: frame.height as usize,
            rgba: frame.rgba,
            depth,
        }
    }
}
