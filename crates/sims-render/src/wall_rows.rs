//! What a wall draws where its shape is solid but its pattern is empty.
//!
//! The original's plain wall blit (`0x4c4907`, and `0x4c4a77`) decodes each
//! row of the wall shape into one buffer (`0x6c76b8`, cleared to 0xff as it
//! is read) and the same row of the pattern into another (`0x6f0ae8`,
//! 16-bit colours already in the wall's light). It tests the shape's bytes
//! only. The pattern's decoder steps over transparent runs without writing
//! (`0x4ba6bf`), and the colour buffer is never cleared, so a pixel the
//! shape holds and the pattern leaves empty takes whatever an earlier row
//! left in that column: of this wall, or of the last plainly lit wall drawn
//! before it. A row whose shape is empty decodes no pattern (`0x4c4996`
//! steps past it), and neither does a row above or below the view.
//!
//! The install's patterns have such pixels mostly in the edge-on diagonal
//! frame, where a pattern's first column or last row is empty.
//!
//! Walls a lamp's pool reaches are drawn by other blits with buffers of
//! their own (`0x4b7630`, `0x4b7420`, `0x4b780d`); they neither read nor
//! write this one.

use crate::canvas::{Image, RowSpans};
use crate::light::Light;
use std::ops::Range;

/// One plainly lit wall blit, as far as the row buffer sees it.
#[derive(Clone)]
pub(crate) struct Blit<'a> {
    pub pattern: &'a Image,
    pub pattern_spans: &'a RowSpans,
    pub mask_spans: &'a RowSpans,
    pub light: Light,
    /// The sprite rows inside the view, which are the rows decoded.
    pub rows: Range<usize>,
}

impl Blit<'_> {
    /// The rows that decode a pattern row.
    fn decoded(&self) -> impl DoubleEndedIterator<Item = usize> + '_ {
        let end = self
            .rows
            .end
            .min(self.pattern_spans.height)
            .min(self.mask_spans.height);
        (self.rows.start..end.max(self.rows.start)).filter(|&y| !self.mask_spans.row(y).is_empty())
    }

    /// The lit colour of pattern pixel (`x`, `y`).
    fn color(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.pattern.width + x) * 4;
        let p = &self.pattern.rgba[i..i + 3];
        self.light.apply([p[0], p[1], p[2]])
    }

    /// Whether the pattern has pixel (`x`, `y`).
    fn has(&self, x: usize, y: usize) -> bool {
        self.pattern_spans
            .row(y)
            .iter()
            .any(|s| (s.start as usize..s.end as usize).contains(&x))
    }

    /// The columns of row `y` the shape holds and the pattern leaves empty.
    fn empty_under_shape(&self, y: usize) -> impl Iterator<Item = usize> + '_ {
        let pattern = self.pattern_spans.row(y);
        let width = self.pattern_spans.width;
        self.mask_spans.row(y).iter().flat_map(move |m| {
            let (start, end) = (m.start as usize, (m.end as usize).min(width));
            let covered = pattern
                .iter()
                .any(|p| p.start as usize <= start && end <= p.end as usize);
            let end = if covered { start } else { end };
            (start..end.max(start)).filter(move |&x| {
                !pattern
                    .iter()
                    .any(|p| (p.start as usize..p.end as usize).contains(&x))
            })
        })
    }

    /// Whether the shape holds a pixel the pattern leaves empty.
    pub(crate) fn reads_leftovers(&self) -> bool {
        self.decoded()
            .any(|y| self.empty_under_shape(y).next().is_some())
    }
}

/// The colour buffer: what the plainly lit wall blits so far left in each
/// column. `None` in a column nothing has written.
#[derive(Default)]
pub(crate) struct Colors(Vec<Option<[u8; 3]>>);

impl Colors {
    /// Passes a whole blit through: each column keeps the last pixel the
    /// pattern has there in a row decoded.
    pub(crate) fn write(&mut self, blit: &Blit<'_>) {
        let width = blit.pattern_spans.width;
        if self.0.len() < width {
            self.0.resize(width, None);
        }
        // From the last row up, only the columns still to be found.
        let mut missing: Vec<usize> = (0..width).collect();
        for y in blit.decoded().rev() {
            missing.retain(|&x| {
                let has = blit.has(x, y);
                if has {
                    self.0[x] = Some(blit.color(x, y));
                }
                !has
            });
            if missing.is_empty() {
                break;
            }
        }
    }

    /// The pixels of `this`, the next blit, that the shape holds and the
    /// pattern leaves empty, each as sprite column, row and the colour
    /// left there by the blits before and by its own rows above. A column
    /// nothing has written is left out. The buffer is left as it was.
    pub(crate) fn leftovers(&self, this: &Blit<'_>) -> Vec<(usize, usize, [u8; 3])> {
        // The columns looked at, each with the row of `this` that last
        // wrote it.
        let mut looked: Vec<(usize, Option<usize>)> = Vec::new();
        for y in this.decoded() {
            for x in this.empty_under_shape(y) {
                if let Err(i) = looked.binary_search_by_key(&x, |&(x, _)| x) {
                    looked.insert(i, (x, None));
                }
            }
        }
        let mut found = Vec::new();
        if looked.is_empty() {
            return found;
        }
        for y in this.decoded() {
            for x in this.empty_under_shape(y) {
                let wrote = looked
                    .binary_search_by_key(&x, |&(x, _)| x)
                    .ok()
                    .and_then(|i| looked[i].1);
                let left = match wrote {
                    Some(above) => Some(this.color(x, above)),
                    None => self.0.get(x).copied().flatten(),
                };
                if let Some(color) = left {
                    found.push((x, y, color));
                }
            }
            for (x, wrote) in &mut looked {
                if this.has(*x, y) {
                    *wrote = Some(y);
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An image from rows of letters: `.` is transparent, and any other
    /// letter is an opaque grey of 8 times its place after `a`.
    fn image(rows: &[&str]) -> (Image, RowSpans) {
        let image = Image {
            width: rows[0].len(),
            height: rows.len(),
            rgba: rows
                .iter()
                .flat_map(|row| row.bytes())
                .flat_map(|b| match b {
                    b'.' => [0; 4],
                    b => [(b - b'a') * 8, (b - b'a') * 8, (b - b'a') * 8, 255],
                })
                .collect(),
            depth: None,
        };
        let spans = RowSpans::for_sprite(&image);
        (image, spans)
    }

    fn grey(letter: u8) -> [u8; 3] {
        [(letter - b'a') * 8; 3]
    }

    fn blit<'a>(
        pattern: &'a (Image, RowSpans),
        mask: &'a (Image, RowSpans),
        rows: Range<usize>,
    ) -> Blit<'a> {
        Blit {
            pattern: &pattern.0,
            pattern_spans: &pattern.1,
            mask_spans: &mask.1,
            light: Light::FULL,
            rows,
        }
    }

    fn leftovers(earlier: &[Blit<'_>], this: &Blit<'_>) -> Vec<(usize, usize, [u8; 3])> {
        let mut colors = Colors::default();
        for blit in earlier {
            colors.write(blit);
        }
        colors.leftovers(this)
    }

    #[test]
    fn a_pattern_that_fills_its_shape_leaves_nothing_over() {
        let pattern = image(&["bc", "de"]);
        let mask = image(&["x.", "xx"]);
        let first = image(&["ff", "ff"]);
        let earlier = [blit(&first, &mask, 0..2)];
        assert!(leftovers(&earlier, &blit(&pattern, &mask, 0..2)).is_empty());
    }

    #[test]
    fn an_empty_pixel_takes_the_last_row_an_earlier_wall_wrote() {
        let older = image(&["hh", "ii"]);
        let old = image(&["bc", "de", ".f"]);
        let solid = image(&["xx", "xx", "xx"]);
        let pattern = image(&[".k", ".l", ".."]);
        let earlier = [blit(&older, &solid, 0..2), blit(&old, &solid, 0..3)];
        // Column 0 keeps `d`, the last the earlier wall wrote there; column
        // 1's empty pixel takes this wall's own row above.
        assert_eq!(
            leftovers(&earlier, &blit(&pattern, &solid, 0..3)),
            [
                (0, 0, grey(b'd')),
                (0, 1, grey(b'd')),
                (0, 2, grey(b'd')),
                (1, 2, grey(b'l')),
            ]
        );
    }

    #[test]
    fn rows_out_of_view_or_with_an_empty_shape_decode_nothing() {
        let old = image(&["b", "c", "d", "e"]);
        // Row 2's shape is empty and row 3 is below the view, so the last
        // row decoded is row 1.
        let holed = image(&["x", "x", ".", "x"]);
        let solid = image(&["x", "x"]);
        let pattern = image(&[".", "."]);
        let earlier = [blit(&old, &holed, 0..3)];
        assert_eq!(
            leftovers(&earlier, &blit(&pattern, &solid, 1..2)),
            [(0, 1, grey(b'c'))]
        );
        // Nothing decoded at all: the column is unknown and left out.
        let earlier = [blit(&old, &holed, 2..3)];
        assert!(leftovers(&earlier, &blit(&pattern, &solid, 0..2)).is_empty());
    }

    #[test]
    fn a_narrower_wall_leaves_the_columns_past_it_to_older_ones() {
        let wide = image(&["bcd"]);
        let narrow = image(&["e"]);
        let solid = image(&["xxx"]);
        let one = image(&["x"]);
        let pattern = image(&["..."]);
        let earlier = [blit(&wide, &solid, 0..1), blit(&narrow, &one, 0..1)];
        assert_eq!(
            leftovers(&earlier, &blit(&pattern, &solid, 0..1)),
            [(0, 0, grey(b'e')), (1, 0, grey(b'c')), (2, 0, grey(b'd'))]
        );
    }

    #[test]
    fn a_leftover_keeps_the_light_it_was_decoded_in() {
        let old = image(&["z"]);
        let solid = image(&["x"]);
        let pattern = image(&["."]);
        let dim = Light::from_fraction(0.25, 1.0);
        let earlier = [Blit {
            light: dim,
            ..blit(&old, &solid, 0..1)
        }];
        assert_ne!(dim.apply(grey(b'z')), grey(b'z'));
        assert_eq!(
            leftovers(&earlier, &blit(&pattern, &solid, 0..1)),
            [(0, 0, dim.apply(grey(b'z')))]
        );
    }
}
