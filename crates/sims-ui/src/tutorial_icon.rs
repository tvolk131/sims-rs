//! The event owner's icon (`cTutorialIcon`, vtable `0x669c90`): a 45 by 45
//! window at the lot view's top right that shows `BMP_` 300 from the
//! object that owns interface events (`World::event_owner`).
//!
//! - It is made with the view (0x4d0759, kept at `[view+0x11ac]`) and
//!   placed at 0x4f4b8f with its top-right corner at `(view.right - 1,
//!   view.top + 1)` (0x4ff9b0): at 800 wide it covers `(754, 1)` to
//!   `(799, 46)`.
//! - Its refresh (0x4ffd1d, on signal 0x107 from the set-event-owner
//!   routine 0x444bc8 and on 0xf6, a house load) hides it when there is no
//!   lot or no owner; otherwise it shows it, reloads the bitmap and puts it
//!   back home.
//! - It draws (0x4ffd9d) the bitmap's cell (0, 0) opaque, with no colour
//!   key; without a bitmap, three nested one-pixel frames, black, white,
//!   black, unfilled.
//! - Both mouse handlers (0x4ffefa, 0x525be1) return 1: presses on it
//!   never reach the lot.
//!
//! Left presses run the event owner's `"show situation info"` named tree
//! synchronously (`0x4ffefa` -> `0x444c73` -> `0x452bed`), wired in `sims-game`
//! and `sims-vm`; see `docs/decisions/20261201-tutorial-icon-click-and-autosave.md`.
//! The outline zoom to and from an anchored dialog (`0x4ffbb3`) is not drawn
//! here; see `docs/decisions/20261201-budget-dialog-and-tutorial-icon.md`.

use crate::frame::{Frame, Rect};
use sims_content::{Catalog, Index};
use sims_formats::bitmap::{self, Image};
use sims_formats::iff::Iff;

/// The owner's `BMP_` chunk (0x4ff846, `push 0x12c`).
pub const BITMAP: u16 = 300;
/// The window's side (`+0xf8`, `+0xfc` at 0x4ff6f8).
pub const SIDE: i32 = 45;
/// The frames' colours, outer to inner (0x4ffe54..0x4ffee4).
const FRAMES: [[u8; 3]; 3] = [[0, 0, 0], [255, 255, 255], [0, 0, 0]];

/// The window's home in a lot view at `view`: its top-right corner one
/// pixel in from the view's (0x4f4b8f..0x4f4bb7 -> 0x4ff9b0).
pub fn home(view: Rect) -> Rect {
    Rect::new(view.x + view.width - 1 - SIDE, view.y + 1, SIDE, SIDE)
}

/// How the bitmap is cut into cells (0x4ff88f..0x4ff8dc): rows start at
/// 6 and columns at 1; a bitmap exactly 45 wide sets columns to 1 and one
/// exactly 45 high sets rows to 1. Neither is ever set back, so the grid
/// is kept from one bitmap to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    pub rows: u32,
    pub columns: u32,
}

impl Default for Grid {
    fn default() -> Self {
        Self {
            rows: 6,
            columns: 1,
        }
    }
}

impl Grid {
    /// Takes in a newly loaded `width` by `height` bitmap, and returns its
    /// cell (0, 0).
    pub fn cell(&mut self, width: u32, height: u32) -> Rect {
        if width == SIDE as u32 {
            self.columns = 1;
        }
        if height == SIDE as u32 {
            self.rows = 1;
        }
        let size = |n: u32, parts: u32| i32::try_from(n / parts.max(1)).unwrap_or(i32::MAX);
        Rect::new(0, 0, size(width, self.columns), size(height, self.rows))
    }
}

/// The owner's picture, as the refresh loaded it.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub image: Image,
    /// Cell (0, 0), the only one drawn.
    pub cell: Rect,
}

/// `BMP_` 300 of the object of type `guid`, from its own file
/// (0x5a5752), or None when it has none or it does not read.
pub fn load(guid: u32, index: &Index, catalog: &Catalog) -> Option<Image> {
    let object = catalog.object(guid)?;
    let bytes = index.resources.get(object.resource)?.read().ok()?;
    let iff = Iff::parse(bytes).ok()?;
    bitmap::bmp(iff.data(iff.get(b"BMP_", BITMAP)?)).ok()
}

/// Draws the icon at `rect`: `picture`'s cell, opaque and cut to the
/// window, or the three frames without one.
pub fn draw(frame: &mut Frame, rect: Rect, picture: Option<&Picture>) {
    if let Some(picture) = picture {
        let cell = Rect::new(
            picture.cell.x,
            picture.cell.y,
            picture.cell.width.min(rect.width),
            picture.cell.height.min(rect.height),
        );
        frame.draw(&picture.image, cell, [rect.x, rect.y]);
        return;
    }
    for (inset, rgb) in FRAMES.into_iter().enumerate() {
        let inset = inset as i32;
        let [x, y] = [rect.x + inset, rect.y + inset];
        let [w, h] = [rect.width - 2 * inset, rect.height - 2 * inset];
        if w <= 0 || h <= 0 {
            break;
        }
        frame.fill(Rect::new(x, y, w, 1), rgb);
        frame.fill(Rect::new(x, y + h - 1, w, 1), rgb);
        frame.fill(Rect::new(x, y, 1, h), rgb);
        frame.fill(Rect::new(x + w - 1, y, 1, h), rgb);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, rgba: impl Fn(u32, u32) -> [u8; 4]) -> Image {
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                pixels.extend_from_slice(&rgba(x, y));
            }
        }
        Image {
            width,
            height,
            rgba: pixels,
        }
    }

    #[test]
    fn home_is_one_pixel_in_from_the_views_top_right() {
        assert_eq!(home(Rect::new(0, 0, 800, 600)), Rect::new(754, 1, 45, 45));
        assert_eq!(home(Rect::new(0, 0, 1024, 768)), Rect::new(978, 1, 45, 45));
        assert_eq!(home(Rect::new(10, 20, 100, 50)), Rect::new(64, 21, 45, 45));
    }

    #[test]
    fn the_grid_starts_six_rows_high_and_keeps_what_a_square_set() {
        let mut grid = Grid::default();
        // A strip of six 45 by 45 cells shows its top one.
        assert_eq!(grid.cell(45, 270), Rect::new(0, 0, 45, 45));
        assert_eq!(grid, Grid::default());
        // Any other size is cut six rows high too.
        assert_eq!(grid.cell(60, 120), Rect::new(0, 0, 60, 20));
        // A square sets one row, and it sticks: a later strip is whole.
        assert_eq!(grid.cell(45, 45), Rect::new(0, 0, 45, 45));
        assert_eq!(grid.rows, 1);
        assert_eq!(grid.cell(45, 270), Rect::new(0, 0, 45, 270));
    }

    #[test]
    fn a_picture_is_drawn_opaque_and_cut_to_the_window() {
        let mut frame = Frame::new(100, 80, [10, 20, 30]);
        // Magenta and a transparent pixel draw as they are: no key.
        let picture = Picture {
            image: image(45, 270, |x, y| match (x, y) {
                (0, 0) => [255, 0, 255, 255],
                (_, y) if y >= 45 => [0, 255, 0, 255],
                _ => [200, 100, 50, 255],
            }),
            cell: Rect::new(0, 0, 45, 45),
        };
        let rect = home(Rect::new(0, 0, 100, 80));
        draw(&mut frame, rect, Some(&picture));
        assert_eq!(frame.pixel(rect.x, rect.y), Some([255, 0, 255]));
        assert_eq!(frame.pixel(rect.x + 44, rect.y + 44), Some([200, 100, 50]));
        // Nothing past the cell, nor outside the window.
        assert_eq!(frame.pixel(rect.x, rect.y + 45), Some([10, 20, 30]));
        assert_eq!(frame.pixel(rect.x - 1, rect.y), Some([10, 20, 30]));
        assert_eq!(frame.pixel(99, 0), Some([10, 20, 30]));
        // A cell wider and taller than the window is cut to it.
        let mut frame = Frame::new(100, 80, [10, 20, 30]);
        let large = Picture {
            image: image(60, 60, |_, _| [1, 2, 3, 255]),
            cell: Rect::new(0, 0, 60, 60),
        };
        draw(&mut frame, rect, Some(&large));
        assert_eq!(frame.pixel(rect.x + 44, rect.y + 44), Some([1, 2, 3]));
        assert_eq!(frame.pixel(rect.x + 45, rect.y), Some([10, 20, 30]));
        assert_eq!(frame.pixel(rect.x, rect.y + 45), Some([10, 20, 30]));
    }

    #[test]
    fn no_picture_draws_three_unfilled_frames() {
        let background = [10, 20, 30];
        let mut frame = Frame::new(100, 80, background);
        let rect = home(Rect::new(0, 0, 100, 80));
        draw(&mut frame, rect, None);
        let (x, y) = (rect.x, rect.y);
        let (r, b) = (rect.x + 44, rect.y + 44);
        for (inset, rgb) in [(0, [0, 0, 0]), (1, [255, 255, 255]), (2, [0, 0, 0])] {
            for (px, py) in [
                (x + inset, y + 20),
                (r - inset, y + 20),
                (x + 20, y + inset),
                (x + 20, b - inset),
            ] {
                assert_eq!(frame.pixel(px, py), Some(rgb), "inset {inset} at {px},{py}");
            }
        }
        // The inside is left as it was.
        assert_eq!(frame.pixel(x + 3, y + 3), Some(background));
        assert_eq!(frame.pixel(x + 22, y + 22), Some(background));
        assert_eq!(frame.pixel(x - 1, y), Some(background));
    }
}
