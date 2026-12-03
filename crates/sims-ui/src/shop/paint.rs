//! The shop picker's chrome, button, image and text paint helpers.

use super::{
    DETAIL_BG, DIALOG_FALLBACK_BG, DIALOG_FALLBACK_BORDER, LIST_BORDER, TEXT_DISABLED, TEXT_HOVER,
    TEXT_NORMAL, TEXT_SELECTED,
};
use crate::art::Art;
use crate::dialog::{BACKGROUND, BUTTON};
use crate::font::Font;
use crate::frame::{Frame, Rect};
use crate::neighborhood::{self, art_id::POPUP_TILER};
use sims_formats::bitmap::Image;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ButtonState {
    Normal,
    Selected,
    Hover,
    Disabled,
}

impl ButtonState {
    pub(super) const fn cell(self) -> u32 {
        match self {
            Self::Normal => 0,
            Self::Selected => 1,
            Self::Hover => 2,
            Self::Disabled => 3,
        }
    }

    const fn text_color(self) -> [u8; 3] {
        match self {
            Self::Normal => TEXT_NORMAL,
            Self::Selected => TEXT_SELECTED,
            Self::Hover => TEXT_HOVER,
            Self::Disabled => TEXT_DISABLED,
        }
    }
}

pub(super) fn draw_dialog_frame(frame: &mut Frame, art: &Art, rect: Rect) {
    if let Some(tiler) = art.image(BACKGROUND)
        && tiler.width >= 3
        && tiler.height >= 3
    {
        neighborhood::draw_nine_slice(frame, tiler, rect);
    } else {
        frame.fill(rect, DIALOG_FALLBACK_BG);
        draw_outline(frame, rect, DIALOG_FALLBACK_BORDER);
    }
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
    if rect.width <= 0 || rect.height <= 0 {
        return;
    }
    if let Some(img) = art.image(BUTTON)
        && img.width >= 4
        && img.height > 0
    {
        let cw = (img.width / 4) as i32;
        let ch = img.height as i32;
        let sx = cw.saturating_mul(state.cell() as i32);
        draw_three_slice_h(frame, img, Rect::new(sx, 0, cw, ch), rect);
    } else {
        let fill = match state {
            ButtonState::Normal => [38, 60, 148],
            ButtonState::Selected => [22, 112, 168],
            ButtonState::Hover => [64, 96, 196],
            ButtonState::Disabled => [34, 42, 74],
        };
        frame.fill(rect, fill);
        draw_outline(frame, rect, LIST_BORDER);
    }

    if let Some(font) = fonts.into_iter().find_map(|size| art.font(size)) {
        let avail_w = (rect.width - 8).max(8);
        let text_w = font.width(label).min(avail_w);
        let tx = rect.x + ((rect.width - text_w) / 2).max(4);
        let ty = rect.y + ((rect.height - font.line_height) / 2).max(2);
        draw_clipped_text(frame, font, label, [tx, ty], avail_w, state.text_color());
    }
}

pub(super) fn draw_aspect_fit(frame: &mut Frame, image: &Image, bounds: Rect) {
    if image.width == 0 || image.height == 0 || bounds.width <= 0 || bounds.height <= 0 {
        return;
    }
    let iw = i64::from(image.width);
    let ih = i64::from(image.height);
    let bw = i64::from(bounds.width);
    let bh = i64::from(bounds.height);
    let (dw, dh) = if iw * bh >= ih * bw {
        (bw, ((ih * bw) / iw).max(1))
    } else {
        (((iw * bh) / ih).max(1), bh)
    };
    let dx = bounds.x + ((bounds.width - dw as i32) / 2).max(0);
    let dy = bounds.y + ((bounds.height - dh as i32) / 2).max(0);
    let src = Rect::new(
        0,
        0,
        i32::try_from(image.width).unwrap_or(i32::MAX),
        i32::try_from(image.height).unwrap_or(i32::MAX),
    );
    draw_scaled_region(frame, image, src, Rect::new(dx, dy, dw as i32, dh as i32));
}

fn draw_three_slice_h(frame: &mut Frame, image: &Image, src: Rect, dest: Rect) {
    let cap = (src.width / 4).min(dest.width / 2).max(1);
    let mid_src_w = (src.width - cap * 2).max(1);
    let mid_dst_w = (dest.width - cap * 2).max(0);

    draw_scaled_region(
        frame,
        image,
        Rect::new(src.x, src.y, cap, src.height),
        Rect::new(dest.x, dest.y, cap, dest.height),
    );
    if mid_dst_w > 0 {
        draw_scaled_region(
            frame,
            image,
            Rect::new(src.x + cap, src.y, mid_src_w, src.height),
            Rect::new(dest.x + cap, dest.y, mid_dst_w, dest.height),
        );
    }
    draw_scaled_region(
        frame,
        image,
        Rect::new(src.x + src.width - cap, src.y, cap, src.height),
        Rect::new(dest.x + dest.width - cap, dest.y, cap, dest.height),
    );
}

fn draw_scaled_region(frame: &mut Frame, image: &Image, src: Rect, dest: Rect) {
    if src.width <= 0 || src.height <= 0 || dest.width <= 0 || dest.height <= 0 {
        return;
    }
    let fw = i32::try_from(frame.width()).unwrap_or(i32::MAX);
    let fh = i32::try_from(frame.height()).unwrap_or(i32::MAX);
    let x0 = dest.x.max(0);
    let y0 = dest.y.max(0);
    let x1 = dest.x.saturating_add(dest.width).min(fw);
    let y1 = dest.y.saturating_add(dest.height).min(fh);
    for y in y0..y1 {
        let sy = src.y
            + ((i64::from(y - dest.y) * i64::from(src.height)) / i64::from(dest.height)) as i32;
        for x in x0..x1 {
            let sx = src.x
                + ((i64::from(x - dest.x) * i64::from(src.width)) / i64::from(dest.width)) as i32;
            if let (Ok(ux), Ok(uy)) = (u32::try_from(sx), u32::try_from(sy))
                && let Some([r, g, b, a]) = image.pixel(ux, uy)
            {
                frame.blend(x, y, [r, g, b], a);
            }
        }
    }
}

pub(super) fn draw_outline(frame: &mut Frame, rect: Rect, color: [u8; 3]) {
    if rect.width <= 0 || rect.height <= 0 {
        return;
    }
    frame.fill(Rect::new(rect.x, rect.y, rect.width, 1), color);
    frame.fill(
        Rect::new(rect.x, rect.y + rect.height - 1, rect.width, 1),
        color,
    );
    frame.fill(Rect::new(rect.x, rect.y, 1, rect.height), color);
    frame.fill(
        Rect::new(rect.x + rect.width - 1, rect.y, 1, rect.height),
        color,
    );
}

pub(super) fn draw_clipped_text(
    frame: &mut Frame,
    font: &Font,
    text: &str,
    at: [i32; 2],
    max_width: i32,
    color: [u8; 3],
) {
    if max_width <= 0 || text.is_empty() {
        return;
    }
    if font.width(text) <= max_width {
        font.draw(frame, text, at, color);
        return;
    }
    let ellipsis = "...";
    let ellipsis_w = font.width(ellipsis);
    if ellipsis_w > max_width {
        return;
    }
    let mut clipped = String::new();
    for ch in text.chars() {
        clipped.push(ch);
        if font.width(&clipped) + ellipsis_w > max_width {
            clipped.pop();
            break;
        }
    }
    clipped.push_str(ellipsis);
    font.draw(frame, &clipped, at, color);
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
