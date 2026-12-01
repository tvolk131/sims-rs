//! The lot view's picture-in-picture window (`cWinPictureInPicture`,
//! vtable `0x66cec4`, base `cTSWin`): a square at the view's bottom right
//! showing a second, small view of the lot centred on what a Special
//! Effect points at.
//!
//! - It is made with the view (0x4d0976, ctor 0x524e69, kept at
//!   `[view+0x11bc]`), hidden, and shown by 0x525132 when Special Effect
//!   (opcode 35) asks for it without flag 8 (0x4d3816 → 0x525132).
//! - Its side comes from the effect's byte 2 (0x525234, table 0x6f3b60):
//!   [`side`].
//! - It sits 5 pixels in from the view's right and bottom edges
//!   (0x52534b..0x52535a, 0x5252d8, 0x525347): [`place`].
//! - Its close button (UI bitmap 30, four cells, 0xf81f keyed) is 4
//!   pixels in from its top right (0x52527f..0x525296): [`close_rect`].
//! - Its picture (0x525540) is the view drawn at the effect's zoom
//!   (byte 3), the caption over its bottom (font 12, `[0x6f2af4]`, wrapped
//!   to the width less 10, left aligned, its last line 5 above the
//!   bottom; 0x525639..0x525675), and a black 2-pixel frame (0x52573c →
//!   0x5e2a22): [`draw_chrome`].
//!
//! What the window does with presses, its timer and the live view are
//! the game's; see
//! `docs/decisions/20261201-special-effect-pip-autocenter-snapshot.md`.

use crate::art::Art;
use crate::frame::{Frame, Rect};

/// The close button's UI bitmap (0x1e, loaded in Init 0x524f31 by 0x5a578d).
pub const CLOSE: i32 = 30;
/// The close button's cells (0x5e42b2 with 4): normal, pressed, hover,
/// disabled, as every `cTSWinBtn`'s.
pub const CLOSE_CELLS: u32 = 4;
/// The close button's size when its bitmap is missing: the cell size of
/// the dismiss boxes the other windows draw.
pub const CLOSE_FALLBACK: [i32; 2] = [12, 11];
/// The close button's distance from the window's top and right edges
/// (0x52527f..0x525296).
pub const CLOSE_MARGIN: i32 = 4;
/// The window's distance from the view's right and bottom edges.
pub const MARGIN: i32 = 5;
/// The frame's thickness and colour (0x52573c: `+0x50(rect, 0, 2)`).
pub const BORDER: i32 = 2;
const BORDER_RGB: [u8; 3] = [0, 0, 0];
/// The caption's font (`[0x6f2af4]`, slot 12 of 0x6f2ac4).
pub const CAPTION_FONT: u8 = 12;
/// The caption's margin from the window's left, right and bottom.
pub const CAPTION_MARGIN: i32 = 5;
/// The UI bitmaps the window draws.
pub const RESOURCES: [i32; 1] = [CLOSE];

/// The window's side for the effect's size byte (0x525234..0x525255,
/// 0x6f3b60/68/70): 100 below 1, 200 at 1, 300 above.
pub fn side(size: u8) -> i32 {
    match size {
        0 => 100,
        1 => 200,
        _ => 300,
    }
}

/// Where the window of `side` goes in the lot view `view` (the house
/// viewport the panel leaves): its right and bottom edges 5 pixels in
/// from the view's.
///
/// The original places it against the view's whole height less 5 when
/// the panel's strip is collapsed (`CPState+0x230 == 1`, 0x4cfc6e), and
/// less 105 when it is not (155 for the languages 0x4cfde1 names), which
/// for US English is the bottom of the house viewport the strip leaves,
/// less 5, either way.
pub fn place(view: Rect, side: i32) -> Rect {
    Rect::new(
        view.x + view.width - side - MARGIN,
        view.y + view.height - side - MARGIN,
        side,
        side,
    )
}

/// The close button's rectangle in the window `window`.
pub fn close_rect(window: Rect, art: &Art) -> Rect {
    let [w, h] = art
        .cell(CLOSE, CLOSE_CELLS, 0)
        .map_or(CLOSE_FALLBACK, |cell| {
            [
                i32::try_from(cell.width).unwrap_or(0),
                i32::try_from(cell.height).unwrap_or(0),
            ]
        });
    Rect::new(
        window.x + window.width - w - CLOSE_MARGIN,
        window.y + CLOSE_MARGIN,
        w,
        h,
    )
}

/// Draws the window's chrome over its picture, which the caller has put
/// at `window`: the caption (unless the picture is a snapshot's, which
/// skips it), the frame, then the close button in `close_cell`.
pub fn draw_chrome(
    frame: &mut Frame,
    window: Rect,
    caption: Option<&str>,
    close_cell: u32,
    art: &Art,
) {
    if let (Some(text), Some(font)) = (caption.filter(|t| !t.is_empty()), art.font(CAPTION_FONT)) {
        let lines = font.break_lines(text, window.width - 2 * CAPTION_MARGIN);
        let count = i32::try_from(lines.len()).unwrap_or(i32::MAX);
        let bottom = window.y + window.height - CAPTION_MARGIN;
        let top = bottom.saturating_sub(count.saturating_mul(font.line_height));
        for (i, line) in lines.iter().enumerate() {
            let y = top + i32::try_from(i).unwrap_or(0) * font.line_height;
            font.draw(
                frame,
                line,
                [window.x + CAPTION_MARGIN, y],
                crate::hud::LABEL,
            );
        }
    }
    let [x0, y0] = [window.x, window.y];
    let [x1, y1] = [window.x + window.width, window.y + window.height];
    frame.fill(Rect::new(x0, y0, window.width, BORDER), BORDER_RGB);
    frame.fill(Rect::new(x0, y1 - BORDER, window.width, BORDER), BORDER_RGB);
    frame.fill(Rect::new(x0, y0, BORDER, window.height), BORDER_RGB);
    frame.fill(
        Rect::new(x1 - BORDER, y0, BORDER, window.height),
        BORDER_RGB,
    );
    let close = close_rect(window, art);
    if let Some(cell) = art.cell(CLOSE, CLOSE_CELLS, close_cell) {
        frame.draw_all(&cell, [close.x, close.y]);
    } else {
        for x in close.x..close.x + close.width {
            frame.blend(x, close.y, crate::hud::LABEL, 255);
            frame.blend(x, close.y + close.height - 1, crate::hud::LABEL, 255);
        }
        for y in close.y..close.y + close.height {
            frame.blend(close.x, y, crate::hud::LABEL, 255);
            frame.blend(close.x + close.width - 1, y, crate::hud::LABEL, 255);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_follow_the_size_byte() {
        assert_eq!([side(0), side(1), side(2), side(255)], [100, 200, 300, 300]);
    }

    #[test]
    fn the_window_sits_five_in_from_the_views_bottom_right() {
        // The strip open: the house viewport is 800 by 500.
        let view = Rect::new(0, 0, 800, 500);
        assert_eq!(place(view, 200), Rect::new(595, 295, 200, 200));
        // Collapsed: the view's whole height.
        let view = Rect::new(0, 0, 800, 600);
        assert_eq!(place(view, 100), Rect::new(695, 495, 100, 100));
    }

    #[test]
    fn the_close_button_sits_four_in_from_the_top_right() {
        let art = Art::default();
        let window = Rect::new(595, 295, 200, 200);
        assert_eq!(close_rect(window, &art), Rect::new(779, 299, 12, 11));
    }

    #[test]
    fn the_chrome_frames_the_picture_and_leaves_the_middle() {
        let art = Art::default();
        let mut frame = Frame::new(40, 40, [9, 9, 9]);
        let window = Rect::new(5, 5, 30, 30);
        draw_chrome(&mut frame, window, Some("made-up caption"), 0, &art);
        for (x, y) in [(5, 5), (6, 6), (34, 34), (33, 20), (5, 20), (20, 33)] {
            assert_eq!(frame.pixel(x, y), Some(BORDER_RGB), "({x}, {y})");
        }
        // Inside the frame and away from the button, the picture stays.
        assert_eq!(frame.pixel(10, 20), Some([9, 9, 9]));
        // Outside the window, nothing is drawn.
        assert_eq!(frame.pixel(4, 4), Some([9, 9, 9]));
        assert_eq!(frame.pixel(35, 35), Some([9, 9, 9]));
    }
}
