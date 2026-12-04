//! Drawing helpers several windows share: the dialog frame and button over
//! the shared dialog art, outlines, scaled image regions and clipped text.
//!
//! Each was a private copy in the Reference Book, Phone Book, Save Manager,
//! shop, co-op lobby, cheat console, neighborhood, Family Bin, loading and
//! travel modules; the copies were identical, so the windows draw the same
//! pixels through these.

use crate::art::Art;
use crate::dialog::{BACKGROUND, BUTTON};
use crate::font::Font;
use crate::frame::{Frame, Rect};
use crate::neighborhood;
use sims_formats::bitmap::Image;

const TEXT_NORMAL: [u8; 3] = [195, 205, 205];
const TEXT_HOVER: [u8; 3] = [255, 255, 255];
const TEXT_SELECTED: [u8; 3] = [0, 255, 255];
const TEXT_DISABLED: [u8; 3] = [0x40, 0x5d, 0x5f];

/// The dialog frame's fill and border when the art has no background tiler.
const DIALOG_FALLBACK_BG: [u8; 3] = [24, 34, 112];
const DIALOG_FALLBACK_BORDER: [u8; 3] = [96, 132, 224];

/// A dialog button's look: its cell in the four-cell [`BUTTON`] sheet and
/// its label's color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonState {
    Normal,
    Selected,
    Hover,
    Disabled,
}

impl ButtonState {
    pub(crate) const fn cell(self) -> u32 {
        match self {
            Self::Normal => 0,
            Self::Selected => 1,
            Self::Hover => 2,
            Self::Disabled => 3,
        }
    }

    pub(crate) const fn text_color(self) -> [u8; 3] {
        match self {
            Self::Normal => TEXT_NORMAL,
            Self::Selected => TEXT_SELECTED,
            Self::Hover => TEXT_HOVER,
            Self::Disabled => TEXT_DISABLED,
        }
    }
}

/// The dialog background tiled over `rect` as a nine-slice, or a flat
/// fill with an outline when the art has no usable tiler.
pub(crate) fn draw_dialog_frame(frame: &mut Frame, art: &Art, rect: Rect) {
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

/// A button over `rect`: the [`BUTTON`] sheet's cell for `state` stretched
/// as a three-slice (or a flat fill outlined in `fallback_border` without
/// the sheet), and `label` centered in the first of `fonts` the art has.
pub(crate) fn draw_button(
    frame: &mut Frame,
    art: &Art,
    rect: Rect,
    label: &str,
    state: ButtonState,
    fallback_border: [u8; 3],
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
        draw_outline(frame, rect, fallback_border);
    }

    if let Some(font) = fonts.into_iter().find_map(|size| art.font(size)) {
        let avail_w = (rect.width - 8).max(8);
        let text_w = font.width(label).min(avail_w);
        let tx = rect.x + ((rect.width - text_w) / 2).max(4);
        let ty = rect.y + ((rect.height - font.line_height) / 2).max(2);
        draw_clipped_text(frame, font, label, [tx, ty], avail_w, state.text_color());
    }
}

/// `src` of `image` stretched over `dest` with fixed end caps: a quarter of
/// the source width each, at most half the destination.
pub(crate) fn draw_three_slice_h(frame: &mut Frame, image: &Image, src: Rect, dest: Rect) {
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

/// `src` of `image` scaled (nearest pixel) over `dest`, clipped to the
/// frame and blended by each pixel's alpha.
pub(crate) fn draw_scaled_region(frame: &mut Frame, image: &Image, src: Rect, dest: Rect) {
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

/// The whole of `image` scaled to fit `bounds`, keeping its aspect ratio,
/// centered.
pub(crate) fn draw_aspect_fit(frame: &mut Frame, image: &Image, bounds: Rect) {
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

/// A one-pixel border just inside `rect`.
pub(crate) fn draw_outline(frame: &mut Frame, rect: Rect, color: [u8; 3]) {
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

/// `text` at `at`, cut to `max_width` with a trailing `...` when it does
/// not fit; nothing when even the `...` does not fit.
pub(crate) fn draw_clipped_text(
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

/// `color` blended at `alpha` over `rect`, clipped to the frame.
pub(crate) fn fill_alpha(frame: &mut Frame, rect: Rect, color: [u8; 3], alpha: u8) {
    let fw = frame.width() as i32;
    let fh = frame.height() as i32;
    let x0 = rect.x.max(0);
    let y0 = rect.y.max(0);
    let x1 = (rect.x + rect.width).min(fw);
    let y1 = (rect.y + rect.height).min(fh);
    for y in y0..y1 {
        for x in x0..x1 {
            frame.blend(x, y, color, alpha);
        }
    }
}

/// The art's font of size `preferred`, else of size 10, 9 or 8.
pub(crate) fn pick_font(art: &Art, preferred: u8) -> Option<&Font> {
    art.font(preferred)
        .or_else(|| art.font(10))
        .or_else(|| art.font(9))
        .or_else(|| art.font(8))
}
