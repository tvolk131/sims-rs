//! The shop picker's chrome, button, image and text paint helpers.

use super::{DETAIL_BG, LIST_BORDER};
use crate::art::Art;
use crate::font::Font;
use crate::frame::{Frame, Rect};
use crate::neighborhood::{self, art_id::POPUP_TILER};
use crate::painting;
pub(super) use crate::painting::{
    ButtonState, draw_aspect_fit, draw_clipped_text, draw_dialog_frame, draw_outline,
};

pub(super) fn draw_button(
    frame: &mut Frame,
    art: &Art,
    rect: Rect,
    label: &str,
    state: ButtonState,
) {
    draw_button_in(frame, art, rect, label, state, [10, 12]);
}

/// [`draw_button`], its label in the first of `fonts` the art has.
pub(super) fn draw_button_in(
    frame: &mut Frame,
    art: &Art,
    rect: Rect,
    label: &str,
    state: ButtonState,
    fonts: [u8; 2],
) {
    painting::draw_button(frame, art, rect, label, state, LIST_BORDER, fonts);
}

pub(super) fn draw_detail_bar(frame: &mut Frame, art: &Art, rect: Rect) {
    if let Some(tiler) = art.image(POPUP_TILER)
        && tiler.width >= 3
        && tiler.height >= 3
    {
        neighborhood::draw_nine_slice(frame, tiler, rect);
    } else {
        frame.fill(rect, DETAIL_BG);
        draw_outline(frame, rect, LIST_BORDER);
    }
}

pub(super) fn draw_wrapped_text(
    frame: &mut Frame,
    font: &Font,
    text: &str,
    rect: Rect,
    color: [u8; 3],
) {
    if rect.width <= 0 || rect.height <= 0 {
        return;
    }
    let lh = font.line_height.max(1);
    let mut y = rect.y;
    let max_y = rect.y + rect.height;
    let mut line = String::new();
    for word in text.split_whitespace() {
        let candidate = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if !line.is_empty() && font.width(&candidate) > rect.width {
            if y + lh > max_y {
                return;
            }
            draw_clipped_text(frame, font, &line, [rect.x, y], rect.width, color);
            y += lh;
            line.clear();
            line.push_str(word);
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() && y + lh <= max_y {
        draw_clipped_text(frame, font, &line, [rect.x, y], rect.width, color);
    }
}
