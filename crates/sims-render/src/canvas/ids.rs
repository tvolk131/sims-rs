//! Taking and reading back which object or person drew each pixel (`Ids`).

use super::*;

impl Ids {
    /// The ID that had drawn the pixel at (`x`, `y`) last when these were
    /// taken, if any had and the pixel is within a captured rectangle.
    pub fn id_at(&self, x: i32, y: i32) -> Option<u16> {
        for r in &self.rects {
            if x >= r.x0 && x < r.x1 && y >= r.y0 && y < r.y1 {
                let w = (r.x1 - r.x0) as usize;
                let idx = r.offset + (y - r.y0) as usize * w + (x - r.x0) as usize;
                return decode_id(self.pool[idx]);
            }
        }
        None
    }

    /// The bounds `[left, top, right, bottom)` of the pixels `id` had drawn
    /// last when these were taken, if any.
    pub fn bounds_of(&self, id: u16) -> Option<[i32; 4]> {
        let mut bounds: Option<[i32; 4]> = None;
        for r in &self.rects {
            let w = (r.x1 - r.x0).max(0) as usize;
            for y in r.y0..r.y1 {
                let row = r.offset + (y - r.y0) as usize * w;
                for x in r.x0..r.x1 {
                    let Some(&raw) = self.pool.get(row + (x - r.x0) as usize) else {
                        continue;
                    };
                    if decode_id(raw) == Some(id) {
                        bounds = Some(bounds.map_or([x, y, x + 1, y + 1], |b| {
                            [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)]
                        }));
                    }
                }
            }
        }
        bounds
    }

    /// Takes `canvas`'s full-screen IDs as they are now, reusing this one's storage.
    /// Bounds capture by `canvas.ids.len()` so undersized canvases preserve all
    /// backed picks matching [`Canvas::id_at`].
    pub fn take(&mut self, canvas: &Canvas) {
        self.rects.clear();
        self.pool.clear();
        if canvas.width == 0 || canvas.height == 0 || canvas.ids.is_empty() {
            return;
        }
        let max_i32 = i32::MAX as usize;
        let backed = canvas.ids.len();
        let full_rows = (backed / canvas.width).min(canvas.height).min(max_i32);
        if full_rows > 0 {
            let row_w = canvas.width.min(max_i32);
            if row_w == canvas.width {
                let pixels = full_rows * canvas.width;
                self.pool.extend_from_slice(&canvas.ids[..pixels]);
            } else {
                self.pool.reserve(full_rows * row_w);
                for y in 0..full_rows {
                    let start = y * canvas.width;
                    self.pool
                        .extend_from_slice(&canvas.ids[start..start + row_w]);
                }
            }
            self.rects.push(IdRect {
                x0: 0,
                y0: 0,
                x1: row_w as i32,
                y1: full_rows as i32,
                offset: 0,
            });
        }
        if full_rows < canvas.height && full_rows < max_i32 {
            let tail_start = full_rows.saturating_mul(canvas.width);
            let partial_cols = backed
                .saturating_sub(tail_start)
                .min(canvas.width)
                .min(max_i32);
            if partial_cols > 0 {
                let offset = self.pool.len();
                self.pool
                    .extend_from_slice(&canvas.ids[tail_start..tail_start + partial_cols]);
                self.rects.push(IdRect {
                    x0: 0,
                    y0: full_rows as i32,
                    x1: partial_cols as i32,
                    y1: (full_rows + 1) as i32,
                    offset,
                });
            }
        }
    }

    /// Takes `canvas`'s IDs only inside `rects` (clipped to the canvas's backed
    /// ID storage), reusing this one's backing allocations. For overlapping rects
    /// captured from the same `canvas` snapshot, every rect stores identical
    /// pixel IDs at their intersection so [`Ids::id_at`] agrees bit-for-bit
    /// with [`Ids::take`] on every pixel inside the union of `rects`. Clips to
    /// backed full rows and any partial tail row before reserving so undersized
    /// canvases with huge declared dimensions never over-allocate.
    pub fn take_rects(&mut self, canvas: &Canvas, rects: &[Rect]) {
        self.rects.clear();
        self.pool.clear();
        if rects.is_empty() || canvas.width == 0 || canvas.height == 0 || canvas.ids.is_empty() {
            return;
        }
        let backed = canvas.ids.len();
        let full_rows = (backed / canvas.width).min(canvas.height);
        let partial_cols = if full_rows < canvas.height {
            backed % canvas.width
        } else {
            0
        };
        let cw = i64::try_from(canvas.width).unwrap_or(i64::MAX);
        let full_rows_i = i64::try_from(full_rows).unwrap_or(i64::MAX);
        let partial_cols_i = i64::try_from(partial_cols).unwrap_or(i64::MAX);
        for &[rx0, ry0, rx1, ry1] in rects {
            let rx0 = i64::from(rx0);
            let ry0 = i64::from(ry0);
            let rx1 = i64::from(rx1);
            let ry1 = i64::from(ry1);
            if rx0 >= rx1 || ry0 >= ry1 {
                continue;
            }
            // 1. Fully backed rows `[0, full_rows)`.
            if full_rows > 0 {
                let x0 = rx0.clamp(0, cw);
                let y0 = ry0.clamp(0, full_rows_i);
                let x1 = rx1.clamp(x0, cw);
                let y1 = ry1.clamp(y0, full_rows_i);
                if x0 < x1
                    && y0 < y1
                    && let (Ok(x0_i), Ok(y0_i), Ok(x1_i), Ok(y1_i)) = (
                        i32::try_from(x0),
                        i32::try_from(y0),
                        i32::try_from(x1),
                        i32::try_from(y1),
                    )
                {
                    let (x0_u, x1_u) = (x0 as usize, x1 as usize);
                    let (y0_u, y1_u) = (y0 as usize, y1 as usize);
                    let rect_w = x1_u - x0_u;
                    let offset = self.pool.len();
                    self.pool.reserve(rect_w * (y1_u - y0_u));
                    for y in y0_u..y1_u {
                        let start = y * canvas.width + x0_u;
                        self.pool
                            .extend_from_slice(&canvas.ids[start..start + rect_w]);
                    }
                    self.rects.push(IdRect {
                        x0: x0_i,
                        y0: y0_i,
                        x1: x1_i,
                        y1: y1_i,
                        offset,
                    });
                }
            }
            // 2. Optional partially backed tail row `y == full_rows`.
            if partial_cols > 0
                && ry0 <= full_rows_i
                && ry1 > full_rows_i
                && let (Ok(row_i), Ok(row_end_i)) =
                    (i32::try_from(full_rows_i), i32::try_from(full_rows_i + 1))
            {
                let px0 = rx0.clamp(0, partial_cols_i);
                let px1 = rx1.clamp(px0, partial_cols_i);
                if px0 < px1
                    && let (Ok(px0_i), Ok(px1_i)) = (i32::try_from(px0), i32::try_from(px1))
                {
                    let tail_start = full_rows * canvas.width + px0 as usize;
                    let len = (px1 - px0) as usize;
                    let offset = self.pool.len();
                    self.pool
                        .extend_from_slice(&canvas.ids[tail_start..tail_start + len]);
                    self.rects.push(IdRect {
                        x0: px0_i,
                        y0: row_i,
                        x1: px1_i,
                        y1: row_end_i,
                        offset,
                    });
                }
            }
        }
    }

    /// Number of `u16` pixel ID entries currently stored (for diagnostics & tests).
    pub fn stored_pixels(&self) -> usize {
        self.pool.len()
    }
}
