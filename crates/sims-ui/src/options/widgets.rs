//! The Options help balloon and Quick Tips tooltip, and the checkbox,
//! radio and volume slider drawing and hit math.

use super::*;

/// Width and height of one cell of `optslideron.bmp` / `optslideroff.bmp`
/// (44×14 split into 4 cells: left cap, middle tile, right cap, thumb).
pub const SLIDER_CELL_WIDTH: i32 = 11;
pub const SLIDER_HEIGHT: i32 = 14;

/// A laid-out Options help balloon (`cWinOptions` -> `cWinBalloon`,
/// `0x516719..0x51679a`, `0x50fc30..0x50fea6`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionsBalloon {
    pub rect: Rect,
    pub help: OptionsHelp,
    pub title: String,
    pub lines: Vec<String>,
    pub bitmap: i32,
    pub text_left: i32,
}

const BALLOON_WIDTH: i32 = 559;
const BALLOON_MIN_HEIGHT: i32 = 127;
const BALLOON_PADDING: i32 = 24;
const BALLOON_SLOT_WIDTH: i32 = 168;
const BALLOON_SLOT_HEIGHT: i32 = 127;
const BALLOON_TEXT_RIGHT: i32 = 535;
const BALLOON_TEXT_INDENT: i32 = 10;
const BALLOON_TITLE_TOP: i32 = 12;
const BALLOON_TITLE_FONT: u8 = 10;
const BALLOON_BODY_FONT: u8 = 9;
const TOOLTIP_BACK: [u8; 3] = rgb565(0x000a);

/// Lays out an Options help balloon anchored above `strip` (`0x50fc30..0x50fd40`).
///
/// Options fills the shared balloon (`[esi+0x198]`: `0x5106bc`,
/// `0x5106ea`, `0x5103fe` with the picture in the left slot) and shows it
/// through `0x50fa95` (`0x51675f..0x51679a`), so its body is laid out by
/// the same rule as every live-panel balloon ([`crate::balloon::lay_out`]):
/// broken by the font's own line fit to 535 less the text's left edge (530,
/// or 367 beside a picture), and as tall as the title's line and the body's
/// lines plus 24, at least 127. Only a window narrower than the balloon
/// narrows the text further, by what the balloon loses.
pub fn layout_balloon(
    strip: Rect,
    help: OptionsHelp,
    texts: &OptionsTexts,
    art: Option<&Art>,
) -> OptionsBalloon {
    let (title, body) = texts.help_text(help);
    let title = if title.is_empty() {
        format!("{help:?}")
    } else {
        title.to_owned()
    };
    let bitmap = help_bitmap(help);
    let has_picture = art.is_some_and(|a| a.image(bitmap).is_some());
    let text_left = if has_picture { BALLOON_SLOT_WIDTH } else { 5 };
    let window_w = strip.x.saturating_add(strip.width);
    let width = BALLOON_WIDTH.min(window_w.max(1));
    let text_w = (BALLOON_TEXT_RIGHT - text_left - (BALLOON_WIDTH - width)).max(60);
    let title_h = art
        .and_then(|a| a.font(BALLOON_TITLE_FONT))
        .map_or(16, |f| f.line_height.max(1));
    let (lines, body_line_h) = match art.and_then(|a| a.font(BALLOON_BODY_FONT)) {
        Some(font) => (font.break_lines(body, text_w), font.line_height.max(1)),
        None => (
            if body.is_empty() {
                Vec::new()
            } else {
                vec![body.to_owned()]
            },
            14,
        ),
    };
    let text_h = title_h + body_line_h * i32::try_from(lines.len()).unwrap_or(0);
    let height = (text_h + BALLOON_PADDING).max(BALLOON_MIN_HEIGHT);
    // `0x5100b2..0x5100c7`: native Options help balloons anchor to the right
    // edge of the window (`window_w - width`), clamping at `0` on narrow widths.
    let x = (window_w - width).max(0);
    let y = (strip.y - height).max(0);
    OptionsBalloon {
        rect: Rect::new(x, y, width, height),
        help,
        title,
        lines,
        bitmap,
        text_left,
    }
}

/// Draws an [`OptionsBalloon`] using 9-slice `PopupInfoTiles.bmp` (`3008`),
/// its `kPopupOpt*` illustration (`3700..3717`), title (font 10), and body
/// lines (font 9).
pub fn draw_balloon(frame: &mut Frame, art: &Art, balloon: &OptionsBalloon) {
    let r = balloon.rect;
    if let Some(sheet) = art.image(dialog::BACKGROUND) {
        dialog::draw_nine_slice(frame, sheet, r);
    } else {
        frame.fill(r, TOOLTIP_BACK);
    }
    if let Some(pic) = art.image(balloon.bitmap) {
        let px = r.x + (BALLOON_SLOT_WIDTH - i32::try_from(pic.width).unwrap_or(0)) / 2;
        let py = r.y + (BALLOON_SLOT_HEIGHT - i32::try_from(pic.height).unwrap_or(0)) / 2;
        frame.draw_all(pic, [px, py]);
    }
    let tx = r.x.saturating_add(balloon.text_left + BALLOON_TEXT_INDENT);
    let mut ty = r.y.saturating_add(BALLOON_TITLE_TOP);
    if let Some(font) = art.font(BALLOON_TITLE_FONT) {
        font.draw(frame, &balloon.title, [tx, ty], LABEL);
        // The body starts on the title's next line (`0x50fc30`).
        ty = ty.saturating_add(font.line_height.max(1));
    }
    if let Some(font) = art.font(BALLOON_BODY_FONT) {
        let step = font.line_height.max(1);
        for line in &balloon.lines {
            font.draw(frame, line, [tx, ty], LABEL);
            ty = ty.saturating_add(step);
        }
    }
}

/// Draws `balloon` at `alpha`, for its 250 ms fade (the Options help
/// balloon opens and closes through the same `cWinBalloon` code as the
/// live panel's, `0x516615`/`0x51679a`, `0x5165ac`/`0x516734`).
pub fn draw_balloon_with_alpha(frame: &mut Frame, art: &Art, balloon: &OptionsBalloon, alpha: u8) {
    if alpha == 255 {
        draw_balloon(frame, art, balloon);
        return;
    }
    crate::balloon::composite(frame, balloon.rect, alpha, |scratch, [x0, y0]| {
        let mut shifted = balloon.clone();
        shifted.rect.x -= x0;
        shifted.rect.y -= y0;
        draw_balloon(scratch, art, &shifted);
    });
}

/// Computes the screen rectangle of a Quick Tip tooltip box above `anchor`
/// (`0x517a6f`), matching [`draw_tooltip`] byte-for-byte.
pub fn tooltip_rect(size: [i32; 2], art: &Art, anchor: Rect, text: &str) -> Option<Rect> {
    let font = art.font(LABEL_FONT)?;
    if text.is_empty() {
        return None;
    }
    let pad_x = 5;
    let pad_y = 2;
    let w = font.width(text) + pad_x * 2;
    let h = font.line_height.max(1) + pad_y * 2;
    let x = (anchor.x + (anchor.width - w) / 2).clamp(0, (size[0] - w).max(0));
    let y = (anchor.y - h - 2).clamp(0, (size[1] - h).max(0));
    Some(Rect::new(x, y, w, h))
}

/// Draws a Quick Tip tooltip box above an Options button (`0x517a6f`).
pub fn draw_tooltip(frame: &mut Frame, art: &Art, anchor: Rect, text: &str) {
    let fw = i32::try_from(frame.width()).unwrap_or(i32::MAX);
    let fh = i32::try_from(frame.height()).unwrap_or(i32::MAX);
    let Some(r) = tooltip_rect([fw, fh], art, anchor, text) else {
        return;
    };
    let Some(font) = art.font(LABEL_FONT) else {
        return;
    };
    let pad_x = 5;
    let pad_y = 2;
    frame.fill(r, LABEL);
    frame.fill(
        Rect::new(
            r.x + 1,
            r.y + 1,
            (r.width - 2).max(0),
            (r.height - 2).max(0),
        ),
        TOOLTIP_BACK,
    );
    font.draw(frame, text, [r.x + pad_x, r.y + pad_y], LABEL);
}

/// Computes the x coordinate of a horizontal `cTSWinSlider`'s thumb
/// (`0x5f640e..0x5f64fe`, with margin `[esi + 0xf0] == 0` from `0x5f5dc7`,
/// thumb width `11`, and range `0..=10` from `0x51539c..0x5153ac`).
pub fn slider_thumb_x(rect: Rect, value: u8) -> i32 {
    let travel = (rect.width - SLIDER_CELL_WIDTH).max(0);
    let step = i32::from(value.min(VOLUME_MAX));
    // 0x5f64c6..0x5f64dd: trunc((step * travel) / 10) + start.
    rect.x
        .saturating_add((step * travel) / i32::from(VOLUME_MAX))
}

/// Maps a canvas x coordinate `point_x` on a horizontal `cTSWinSlider` to its
/// discrete volume step `0..=10` (`0x5f633d..0x5f640b`, clamped to `0..=10` by
/// `SetValue` at `0x5f5e50`).
pub fn slider_value_at(rect: Rect, point_x: i32) -> u8 {
    let travel = rect.width - SLIDER_CELL_WIDTH;
    if travel <= 0 {
        return 0;
    }
    let local = point_x.saturating_sub(rect.x);
    // 0x5f6370..0x5f63a4: center on thumb (`local - thumb_w / 2`), clamp to [0, width].
    let clamped = (local - SLIDER_CELL_WIDTH / 2).clamp(0, rect.width);
    // 0x5f63e7..0x5f6408: trunc(clamped * (max - min + 1) / travel) + min.
    let raw = (i64::from(clamped) * i64::from(VOLUME_MAX + 1)) / i64::from(travel);
    raw.clamp(0, i64::from(VOLUME_MAX)) as u8
}

/// Draws a 6-cell toggle (`optcheckbox.bmp` 4953 or `optradio.bmp` 4954)
/// following `cTSWinBtn::GetCell` (`0x5e3ba1..0x5e3c3e`):
/// - enabled: 0 unchecked normal, 1 checked normal, 2 unchecked hover, 3 checked hover;
/// - disabled: 4 unchecked (`0x5e3ba1: push 4; pop ebx` -> `0x5e3ba8: cmp edx, 6; je 0x5e3be6`
///   -> `0x5e3be6: test edi, edi; je 0x5e3c13` -> `0x5e3c15: jne 0x5e3c23` ->
///   `0x5e3c25: je 0x5e3b96` -> `mov [ecx + 0xe8], ebx` storing `4`), 5 checked (`0x5e3c2b`).
pub fn draw_toggle(
    frame: &mut Frame,
    art: &Art,
    rect: Rect,
    id: i32,
    checked: bool,
    enabled: bool,
    hover: bool,
) {
    let cell = if !enabled {
        if checked { 5 } else { 4 }
    } else if checked {
        if hover { 3 } else { 1 }
    } else if hover {
        2
    } else {
        0
    };
    if let Some(image) = art.cell(id, 6, cell) {
        frame.draw_all(&image, [rect.x, rect.y]);
    }
}

/// Draws a horizontal `cTSWinSlider` (`0x5f6091..0x5f6232`):
/// selects `kOptSliderOn` (`4955`) when `value > 0` and `kOptSliderOff`
/// (`4956`) when `value == 0` (`0x516685..0x5166ab`), then draws cell 0 (left
/// cap), tiles cell 1 across the middle track, draws cell 2 (right cap), and
/// draws cell 3 (thumb) at [`slider_thumb_x`].
pub fn draw_slider(frame: &mut Frame, art: &Art, rect: Rect, value: u8) {
    let id = if value == 0 {
        id::SLIDER_OFF
    } else {
        id::SLIDER_ON
    };
    let Some(sheet) = art.image(id) else {
        return;
    };
    let cell_w = i32::try_from(sheet.width / 4).unwrap_or(0);
    let cell_h = i32::try_from(sheet.height).unwrap_or(0);
    if cell_w <= 0 || cell_h <= 0 || rect.width <= 0 {
        return;
    }
    let left_w = cell_w.min(rect.width);
    frame.draw(sheet, Rect::new(0, 0, left_w, cell_h), [rect.x, rect.y]);

    let mid_start = rect.x.saturating_add(cell_w);
    let right_x = rect.x.saturating_add(rect.width).saturating_sub(cell_w);
    let mut x = mid_start;
    while x < right_x {
        let w = cell_w.min(right_x - x);
        frame.draw(sheet, Rect::new(cell_w, 0, w, cell_h), [x, rect.y]);
        x = x.saturating_add(cell_w);
    }
    if right_x >= rect.x {
        let right_w = (rect.x.saturating_add(rect.width) - right_x).min(cell_w);
        frame.draw(
            sheet,
            Rect::new(cell_w * 2, 0, right_w, cell_h),
            [right_x, rect.y],
        );
    }
    let thumb_x = slider_thumb_x(rect, value);
    frame.draw(
        sheet,
        Rect::new(cell_w * 3, 0, cell_w, cell_h),
        [thumb_x, rect.y],
    );
}
