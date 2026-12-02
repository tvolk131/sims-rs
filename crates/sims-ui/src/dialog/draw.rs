//! Drawing a dialog and hit-testing it: its frame, nine-slice art, buttons, choices and text entries.

use super::*;

/// Fallback frame colors used only when [`BACKGROUND`] (`PopupInfoTiles.bmp`,
/// 3008) is absent from `Art` (such as synthetic unit tests).
pub(super) const FILL: [u8; 3] = rgb565(0x000a);
pub(super) const TOP: [u16; 7] = [0x6b75, 0x7395, 0x7bf6, 0x73b5, 0x39d0, 0x108c, 0x002a];
pub(super) const LEFT: [u16; 7] = [0x086a, 0x084a, 0x086a, 0x108b, 0x18cc, 0x108b, 0x002a];
pub(super) const RIGHT: [u16; 7] = [0x0005, 0x0005, 0x0005, 0x0006, 0x0006, 0x0008, 0x0009];
pub(super) const BOTTOM: [u16; 7] = [0x0004, 0x0004, 0x0004, 0x0005, 0x0005, 0x0008, 0x0009];

/// Fallback frame color at `x`, `y` inside a `width` by `height` frame.
pub(super) fn frame_color(x: i32, y: i32, width: i32, height: i32) -> [u8; 3] {
    let edges = [
        (y, &TOP),
        (x, &LEFT),
        (width - 1 - x, &RIGHT),
        (height - 1 - y, &BOTTOM),
    ];
    edges
        .iter()
        .filter(|(d, _)| *d < 7)
        .min_by_key(|(d, _)| *d)
        .map_or(FILL, |(d, edge)| rgb565(edge[*d as usize]))
}

/// Draws a 3×3 tiled 9-slice bitmap (`PopupInfoTiles.bmp` 3008, `GenDlg.bmp`
/// 22, or `HotspotPopupTiler.TGA` 5107) across `rect`, matching
/// `cTSWinMsgBox::OnDraw` (`0x524603..0x524645`) and `cTSWinGenDlg::OnDraw`
/// (`0x5e5a33..0x5e5a77`).
pub fn draw_nine_slice(frame: &mut Frame, sheet: &Image, rect: Rect) {
    draw_nine_slice_alpha(frame, sheet, rect, 255);
}

/// Like [`draw_nine_slice`], modulating every pixel's alpha (including all four
/// corners, edges, and tiled interior) by `alpha` (`0..=255`) through
/// [`Frame::blend`]'s native 5-bit blend table (`0x6e5eac`, matching
/// `cTSWinFade` at `0x5e8c93..0x5e8e10`).
pub fn draw_nine_slice_alpha(frame: &mut Frame, sheet: &Image, rect: Rect, alpha: u8) {
    if alpha <= 7 {
        return;
    }
    let tw = i32::try_from(sheet.width / 3).unwrap_or(0);
    let th = i32::try_from(sheet.height / 3).unwrap_or(0);
    if tw <= 0 || th <= 0 || rect.width <= 0 || rect.height <= 0 {
        return;
    }
    let draw_part = |frame: &mut Frame, src: Rect, at: [i32; 2]| {
        if alpha >= 248 {
            frame.draw(sheet, src, at);
            return;
        }
        let range = |start: i32, length: i32, size: u32, target: i32, limit: u32| {
            let (start, target) = (i64::from(start), i64::from(target));
            let low = 0.max(-start).max(-target);
            let high = i64::from(length)
                .min(i64::from(size) - start)
                .min(i64::from(limit) - target);
            low..high.max(low)
        };
        let xs = range(src.x, src.width, sheet.width, at[0], frame.width());
        for sy in range(src.y, src.height, sheet.height, at[1], frame.height()) {
            for sx in xs.clone() {
                let (ix, iy) = (i64::from(src.x) + sx, i64::from(src.y) + sy);
                if let Some([r, g, b, pa]) = sheet.pixel(ix as u32, iy as u32) {
                    let eff = ((u16::from(pa) * u16::from(alpha) + 127) / 255) as u8;
                    if eff > 7 {
                        let (dx, dy) = (i64::from(at[0]) + sx, i64::from(at[1]) + sy);
                        frame.blend(dx as i32, dy as i32, [r, g, b], eff);
                    }
                }
            }
        }
    };
    let frame_w = i64::from(frame.width());
    let frame_h = i64::from(frame.height());
    let left_w = tw.min(rect.width);
    let right_w = tw.min(rect.width - left_w);
    let top_h = th.min(rect.height);
    let bottom_h = th.min(rect.height - top_h);

    let x_mid_start = i64::from(rect.x) + i64::from(left_w);
    let x_mid_end = i64::from(rect.x) + i64::from(rect.width) - i64::from(right_w);
    let y_mid_start = i64::from(rect.y) + i64::from(top_h);
    let y_mid_end = i64::from(rect.y) + i64::from(rect.height) - i64::from(bottom_h);

    // 4 corners (preserving per-pixel corner alpha & global alpha modulation).
    draw_part(frame, Rect::new(0, 0, left_w, top_h), [rect.x, rect.y]);
    if right_w > 0 {
        draw_part(
            frame,
            Rect::new(tw * 2 + (tw - right_w), 0, right_w, top_h),
            [rect.x.saturating_add(rect.width - right_w), rect.y],
        );
    }
    if bottom_h > 0 {
        draw_part(
            frame,
            Rect::new(0, th * 2 + (th - bottom_h), left_w, bottom_h),
            [rect.x, rect.y.saturating_add(rect.height - bottom_h)],
        );
        if right_w > 0 {
            draw_part(
                frame,
                Rect::new(
                    tw * 2 + (tw - right_w),
                    th * 2 + (th - bottom_h),
                    right_w,
                    bottom_h,
                ),
                [
                    rect.x.saturating_add(rect.width - right_w),
                    rect.y.saturating_add(rect.height - bottom_h),
                ],
            );
        }
    }

    // Clamp tiled spans to the visible frame so huge/offscreen rects stay bounded.
    let vis_x0 = x_mid_start.max(0);
    let vis_x1 = x_mid_end.min(frame_w);
    let vis_y0 = y_mid_start.max(0);
    let vis_y1 = y_mid_end.min(frame_h);
    let tw64 = i64::from(tw);
    let th64 = i64::from(th);

    // Top and bottom edges.
    if vis_x0 < vis_x1 {
        let mut x = vis_x0;
        while x < vis_x1 {
            let phase = ((x - x_mid_start).rem_euclid(tw64)) as i32;
            let step = (tw - phase).min((vis_x1 - x) as i32);
            draw_part(
                frame,
                Rect::new(tw + phase, 0, step, top_h),
                [x as i32, rect.y],
            );
            if bottom_h > 0 {
                draw_part(
                    frame,
                    Rect::new(tw + phase, th * 2 + (th - bottom_h), step, bottom_h),
                    [x as i32, rect.y.saturating_add(rect.height - bottom_h)],
                );
            }
            x += i64::from(step);
        }
    }

    // Left and right edges.
    if vis_y0 < vis_y1 {
        let mut y = vis_y0;
        while y < vis_y1 {
            let phase = ((y - y_mid_start).rem_euclid(th64)) as i32;
            let step = (th - phase).min((vis_y1 - y) as i32);
            draw_part(
                frame,
                Rect::new(0, th + phase, left_w, step),
                [rect.x, y as i32],
            );
            if right_w > 0 {
                draw_part(
                    frame,
                    Rect::new(tw * 2 + (tw - right_w), th + phase, right_w, step),
                    [rect.x.saturating_add(rect.width - right_w), y as i32],
                );
            }
            y += i64::from(step);
        }
    }

    // Center interior tiles.
    if vis_x0 < vis_x1 && vis_y0 < vis_y1 {
        let mut y = vis_y0;
        while y < vis_y1 {
            let py = ((y - y_mid_start).rem_euclid(th64)) as i32;
            let sy = (th - py).min((vis_y1 - y) as i32);
            let mut x = vis_x0;
            while x < vis_x1 {
                let px = ((x - x_mid_start).rem_euclid(tw64)) as i32;
                let sx = (tw - px).min((vis_x1 - x) as i32);
                draw_part(
                    frame,
                    Rect::new(tw + px, th + py, sx, sy),
                    [x as i32, y as i32],
                );
                x += i64::from(sx);
            }
            y += i64::from(sy);
        }
    }
}

/// Pure-state translucent dialog / overlay fade helper matching `cTSWinFade`
/// (`0x5e8c93..0x5e8e10`, converting normalized opacity `0.0..=1.0` to `0..=255`
/// via `round(t * 255.0)` at `0x5e8ddb..0x5e8e0d`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DialogFadeState {
    start_value: f32,
    target_value: f32,
    start_ms: u32,
    end_ms: u32,
}

impl DialogFadeState {
    pub const fn hidden() -> Self {
        Self {
            start_value: 0.0,
            target_value: 0.0,
            start_ms: 0,
            end_ms: 0,
        }
    }

    pub const fn opaque() -> Self {
        Self {
            start_value: 1.0,
            target_value: 1.0,
            start_ms: 0,
            end_ms: 0,
        }
    }

    /// Starts a linear opacity ramp to `target` (`0.0..=1.0`) over `duration_ms`.
    pub fn fade_to(&mut self, target: f32, now_ms: u32, duration_ms: u32) {
        let cur = self.progress(now_ms);
        self.start_value = cur;
        self.target_value = if target.is_finite() {
            target.clamp(0.0, 1.0)
        } else if target.is_sign_positive() && target.is_infinite() {
            1.0
        } else {
            0.0
        };
        self.start_ms = now_ms;
        self.end_ms = now_ms.saturating_add(duration_ms);
    }

    pub fn progress(&self, now_ms: u32) -> f32 {
        if now_ms >= self.end_ms || self.end_ms <= self.start_ms {
            return self.target_value.clamp(0.0, 1.0);
        }
        if now_ms <= self.start_ms {
            return self.start_value.clamp(0.0, 1.0);
        }
        let dur = (self.end_ms - self.start_ms) as f64;
        let rem = (self.end_ms - now_ms) as f64;
        let rate = f64::from(self.target_value - self.start_value) / dur;
        (f64::from(self.target_value) - rem * rate).clamp(0.0, 1.0) as f32
    }

    /// Quantized 8-bit alpha `0..=255` matching `0x5e8ddb..0x5e8e0d`.
    pub fn alpha(&self, now_ms: u32) -> u8 {
        ((f64::from(self.progress(now_ms)) * 255.0 + 0.5).trunc() as i32).clamp(0, 255) as u8
    }

    pub fn is_animating(&self, now_ms: u32) -> bool {
        now_ms < self.end_ms && self.end_ms > self.start_ms
    }
}

/// Like [`draw_with_state`], compositing the entire dialog (including its
/// 9-slice corners, border, text, and buttons) at global opacity `alpha`
/// (`0..=255`) via the native 5-bit blend table (`0x6e5eac`).
pub fn draw_with_state_alpha(
    frame: &mut Frame,
    art: &Art,
    message: &Message,
    layout: &Layout,
    pointer: Option<[i32; 2]>,
    state: &DialogState,
    alpha: u8,
) {
    if alpha <= 7 || layout.rect.width <= 0 || layout.rect.height <= 0 {
        return;
    }
    if alpha >= 248 {
        draw_with_state(frame, art, message, layout, pointer, state);
        return;
    }
    let fw = i32::try_from(frame.width()).unwrap_or(i32::MAX);
    let fh = i32::try_from(frame.height()).unwrap_or(i32::MAX);
    let r = layout.rect;
    let x0 = r.x.clamp(0, fw);
    let y0 = r.y.clamp(0, fh);
    let x1 = r.x.saturating_add(r.width).clamp(x0, fw);
    let y1 = r.y.saturating_add(r.height).clamp(y0, fh);
    let w = (x1 - x0) as u32;
    let h = (y1 - y0) as u32;
    if w == 0 || h == 0 {
        return;
    }
    let mut scratch = Frame::new(w, h, [0, 0, 0]);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            if let Some(bg) = frame.pixel(x0 + x, y0 + y) {
                scratch.blend(x, y, bg, 255);
            }
        }
    }
    let dx = -x0;
    let dy = -y0;
    let shifted = Layout {
        caller: layout.caller,
        rect: r.offset(dx, dy),
        icon: layout
            .icon
            .map(|[x, y]| [x.saturating_add(dx), y.saturating_add(dy)]),
        title: [
            layout.title[0].saturating_add(dx),
            layout.title[1].saturating_add(dy),
        ],
        lines: layout
            .lines
            .iter()
            .map(|(s, [x, y])| (s.clone(), [x.saturating_add(dx), y.saturating_add(dy)]))
            .collect(),
        entry: layout.entry.map(|e| e.offset(dx, dy)),
        secondary_entry: layout.secondary_entry.map(|e| e.offset(dx, dy)),
        choices: layout
            .choices
            .iter()
            .map(|(r, [x, y])| {
                (
                    r.offset(dx, dy),
                    [x.saturating_add(dx), y.saturating_add(dy)],
                )
            })
            .collect(),
        buttons: layout.buttons.iter().map(|b| b.offset(dx, dy)).collect(),
    };
    let shifted_ptr = pointer.map(|[x, y]| [x.saturating_add(dx), y.saturating_add(dy)]);
    draw_with_state(&mut scratch, art, message, &shifted, shifted_ptr, state);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let fx = x0 + x;
            let fy = y0 + y;
            if let (Some(rgb), Some(bg)) = (scratch.pixel(x, y), frame.pixel(fx, fy))
                && rgb != bg
            {
                frame.blend(fx, fy, rgb, alpha);
            }
        }
    }
}

/// Draws the dialog. `pointer` is where the pointer is, for the buttons'
/// hover look.
pub fn draw(
    frame: &mut Frame,
    art: &Art,
    message: &Message,
    layout: &Layout,
    pointer: Option<[i32; 2]>,
) {
    draw_with_state(
        frame,
        art,
        message,
        layout,
        pointer,
        &DialogState::default(),
    );
}

/// Draws the dialog with full interactive chrome state (9-slice
/// [`BACKGROUND`] frame, `45×45` [`ICON_STUB`] portrait backing, 4-state
/// `WinBtn.bmp` buttons, and focused/blinking `cTSWinTextEdit2` input box).
pub fn draw_with_state(
    frame: &mut Frame,
    art: &Art,
    message: &Message,
    layout: &Layout,
    pointer: Option<[i32; 2]>,
    state: &DialogState,
) {
    let r = layout.rect;
    if let Some(sheet) = art.image(message.frame.resource_id()) {
        draw_nine_slice(frame, sheet, r);
    } else {
        // Fallback when `PopupInfoTiles.bmp` (3008) is not loaded.
        let visible = |start: i32, length: i32, size: u32| {
            let start64 = i64::from(start);
            let low = (-start64).max(0);
            let high = i64::from(length).min(i64::from(size) - start64);
            (low..high.max(low)).map(move |n| n as i32)
        };
        for y in visible(r.y, r.height, frame.height()) {
            for x in visible(r.x, r.width, frame.width()) {
                frame.blend(r.x + x, r.y + y, frame_color(x, y, r.width, r.height), 255);
            }
        }
    }
    if let (Some(icon), Some(at)) = (&message.icon, layout.icon) {
        // 0x524660..0x524782: a 45×45 portrait is centered over `SimStub.BMP` (4992).
        if icon.width == 45
            && icon.height == 45
            && let Some(stub) = art.image(ICON_STUB)
        {
            frame.draw_all(stub, at);
            let dx = (i32::try_from(stub.width).unwrap_or(45) - 45) / 2;
            let dy = (i32::try_from(stub.height).unwrap_or(45) - 45) / 2;
            frame.draw_all(icon, [at[0].saturating_add(dx), at[1].saturating_add(dy)]);
        } else {
            frame.draw_all(icon, at);
        }
    }
    let title_font_size = match message.frame {
        FrameStyle::Generic => BODY_FONT,
        FrameStyle::Popup => TITLE_FONT,
    };
    if !message.title.is_empty()
        && !message.presentation.hide_title
        && let Some(font) = art.font(title_font_size)
    {
        font.draw(frame, &message.title, layout.title, LABEL);
    }
    if let Some(font) = art.font(BODY_FONT) {
        for (text, at) in &layout.lines {
            font.draw(frame, text, *at, LABEL);
        }
    }
    for (idx, ((rect, at), label)) in layout.choices.iter().zip(&message.choices).enumerate() {
        draw_choice(frame, art, *rect, idx == state.choice, pointer);
        if let Some(font) = art.font(BODY_FONT) {
            font.draw(frame, label, *at, LABEL);
        }
    }
    if let Some(font) = art.font(BODY_FONT) {
        let unfocused = DialogState {
            focused: false,
            caret_visible: false,
            selection: None,
            ..DialogState::default()
        };
        if let (Some(field), Some(text)) = (layout.entry, &message.entry) {
            let field_state = if state.active_field == 0 {
                state
            } else {
                &unfocused
            };
            draw_entry(frame, font, field, text, field_state);
        }
        if let (Some(field), Some(text)) = (layout.secondary_entry, &message.secondary_entry) {
            let field_state = if state.active_field == 1 {
                state
            } else {
                &unfocused
            };
            if message.save_card {
                // `0x50db67..0x50dc4a`: font 10, black fill (`0`), white text
                // (`[0x6f2a98]`), and no focus outline (`0x5f44ef(0)` / `0x5f44fc(0)`).
                let desc_font = art.font(SAVE_CARD_DESC_FONT).unwrap_or(font);
                draw_multiline_entry(
                    frame,
                    desc_font,
                    field,
                    text,
                    field_state,
                    [SAVE_CARD_DESC_FILL, SAVE_CARD_DESC_INK],
                    false,
                );
            } else {
                draw_entry(frame, font, field, text, field_state);
            }
        }
    }
    for (idx, (rect, label)) in layout.buttons.iter().zip(&message.buttons).enumerate() {
        let disabled = state.is_disabled(idx);
        let hover = !disabled && pointer.is_some_and(|[x, y]| rect.contains(x, y));
        // 0x5e44b4..0x5e45fc: a held button stays visually pressed only while
        // the pointer remains inside it (clearing when the pointer leaves the
        // window or drags outside the button).
        let pressed = !disabled
            && state.pressed_button == Some(idx)
            && pointer.is_some_and(|[x, y]| rect.contains(x, y));
        // 0x5e3b40..0x5e3c3e & 0x4ff509..0x4ff538:
        // cell 0 normal (LABEL), 1 pressed/selected (cyan), 2 hover (white), 3 disabled (dim).
        let (cell_idx, rgb) = if disabled {
            (3, BUTTON_DISABLED)
        } else if pressed {
            (1, BUTTON_SELECTED)
        } else if hover {
            (2, BUTTON_HOVER)
        } else {
            (0, LABEL)
        };
        if !message.presentation.modal {
            draw_dismiss(frame, art, *rect, cell_idx, rgb);
            continue;
        }
        draw_button(frame, art, *rect, label, cell_idx, rgb);
    }
}

/// Draws a `WinBtn` button (`BUTTON`) at `rect` in state `cell` (0 normal,
/// 1 pressed or selected, 2 hover, 3 disabled) with `label` centred on it in
/// `rgb` (0x5e3b40..0x5e3c3e).
pub(crate) fn draw_button(
    frame: &mut Frame,
    art: &Art,
    rect: Rect,
    label: &str,
    cell: u32,
    rgb: [u8; 3],
) {
    if let Some(cell) = art.cell(BUTTON, 4, cell) {
        let w = i32::try_from(cell.width).unwrap_or(0);
        let h = i32::try_from(cell.height).unwrap_or(0);
        // Measured: each half of the cell goes to its end of the
        // button as it is, and the column in the middle fills the gap.
        let end = (w / 2).min(rect.width / 2);
        let right = rect.x.saturating_add(rect.width - end);
        frame.draw(&cell, Rect::new(0, 0, end, h), [rect.x, rect.y]);
        // Only the middle columns inside the frame are visited.
        let first = rect.x.saturating_add(end).max(0);
        let last = right.min(i32::try_from(frame.width()).unwrap_or(i32::MAX));
        for x in first..last {
            frame.draw(&cell, Rect::new(w / 2, 0, 1, h), [x, rect.y]);
        }
        frame.draw(&cell, Rect::new(w - end, 0, end, h), [right, rect.y]);
    }
    if let Some(font) = art.font(BODY_FONT) {
        // Measured: "OK" starts 37 pixels into the 100-pixel button.
        let offset = (i64::from(rect.width) - 1 - i64::from(font.width(label))).div_euclid(2);
        let x = (i64::from(rect.x) + offset).clamp(i64::from(i32::MIN), i64::from(i32::MAX));
        font.draw(frame, label, [x as i32, rect.y.saturating_add(5)], rgb);
    }
}

/// Draws a radio row's box at `rect`: [`RADIO_SELECTED`] when `checked`,
/// [`RADIO`] otherwise, in the hover cell while the pointer is over it;
/// without the art, a square outline, filled when checked.
fn draw_choice(frame: &mut Frame, art: &Art, rect: Rect, checked: bool, pointer: Option<[i32; 2]>) {
    let hover = pointer.is_some_and(|[x, y]| rect.contains(x, y));
    let id = if checked { RADIO_SELECTED } else { RADIO };
    if let Some(image) = art.cell(id, 4, if hover { 2 } else { 0 }) {
        frame.draw_all(&image, [rect.x, rect.y]);
        return;
    }
    for y in rect.y..rect.y.saturating_add(rect.height) {
        for x in rect.x..rect.x.saturating_add(rect.width) {
            let edge = x == rect.x
                || y == rect.y
                || x == rect.x + rect.width - 1
                || y == rect.y + rect.height - 1;
            if edge
                || (checked
                    && (x - rect.x - 4).min(y - rect.y - 4) >= 0
                    && x < rect.x + rect.width - 4
                    && y < rect.y + rect.height - 4)
            {
                frame.blend(x, y, LABEL, 255);
            }
        }
    }
}

/// The radio row whose box is under `point`, if any: only the box takes
/// a press (`0x52780f`), not its label.
pub fn choice_at(layout: &Layout, point: [i32; 2]) -> Option<usize> {
    layout
        .choices
        .iter()
        .position(|(r, _)| r.contains(point[0], point[1]))
}

/// Draws a non-modal dialog's dismiss box at `rect`: the [`DISMISS`] cell
/// for its state, or, without the art, an outline in the state's color.
fn draw_dismiss(frame: &mut Frame, art: &Art, rect: Rect, cell: u32, rgb: [u8; 3]) {
    if let Some(image) = art.cell(DISMISS, 4, cell) {
        frame.draw_all(&image, [rect.x, rect.y]);
        return;
    }
    for x in rect.x..rect.x.saturating_add(rect.width) {
        frame.blend(x, rect.y, rgb, 255);
        frame.blend(x, rect.y + rect.height - 1, rgb, 255);
    }
    for y in rect.y..rect.y.saturating_add(rect.height) {
        frame.blend(rect.x, y, rgb, 255);
        frame.blend(rect.x + rect.width - 1, y, rgb, 255);
    }
}

/// Horizontal scroll offset keeping the caret visible inside `inside_w`.
pub(super) fn entry_slide(font: &Font, text: &str, caret_chars: usize, inside_w: i32) -> i32 {
    let prefix_end = char_byte_index(text, caret_chars);
    let caret = 3i32
        .saturating_add(font.width(&text[..prefix_end]))
        .saturating_add(1);
    caret.saturating_sub(inside_w - 3).max(0)
}

/// Draws the `cTSWinTextEdit2` single-line entry field (`0x523820..0x5238f3`,
/// `0x5f2000..0x5f2388`):
/// - fills the field with `[0x6f2aa4]` (`ENTRY_FILL` = `rgb565(0x000a)`,
///   `0x5f20b6..0x5f20c6`);
/// - draws the text in `LABEL` (`0x5f20df..0x5f21a0`), clipped to the field
///   and scrolled to keep the caret in view;
/// - draws the 1 px vertical caret in `LABEL` (`0x5f22e2..0x5f22f5`) while
///   focused and `state.caret_visible`;
/// - draws the 1 px focus border in `LABEL` (`0x5f2352..0x5f2363`) while
///   focused.
pub(super) fn draw_entry(
    frame: &mut Frame,
    font: &Font,
    field: Rect,
    text: &str,
    state: &DialogState,
) {
    // 0x5f20b6..0x5f20c6: solid background fill (`[esi + 0x148] = [0x6f2aa4]`).
    frame.fill(field, ENTRY_FILL);

    let wide = i32::try_from(frame.width()).unwrap_or(i32::MAX);
    let high = i32::try_from(frame.height()).unwrap_or(i32::MAX);
    if state.focused {
        // 0x5f2352..0x5f2363: 1 px focus border (`[esi + 0x150] = font->GetColor()`).
        let [right, bottom] = [
            field.x.saturating_add(field.width - 1),
            field.y.saturating_add(field.height - 1),
        ];
        let mut dot = |x: i32, y: i32| frame.blend(x, y, LABEL, 255);
        for x in field.x.max(0)..=right.min(wide) {
            dot(x, field.y);
            dot(x, bottom);
        }
        for y in field.y.max(0)..=bottom.min(high) {
            dot(field.x, y);
            dot(right, y);
        }
    }

    let inside = Rect::new(
        field.x.saturating_add(1),
        field.y.saturating_add(1),
        (field.width - 2).max(0),
        (field.height - 2).max(0),
    );
    let left = inside.x.max(0);
    let top = inside.y.max(0);
    let end_x = inside.x.saturating_add(inside.width).min(wide);
    let end_y = inside.y.saturating_add(inside.height).min(high);
    let (Ok(w), Ok(h)) = (u32::try_from(end_x - left), u32::try_from(end_y - top)) else {
        return;
    };
    if w == 0 || h == 0 {
        return;
    }
    let mut under = Frame::new(w, h, ENTRY_FILL);
    let line = font.line_height.clamp(0, inside.height);
    let caret_chars = state.caret_in(text);
    let prefix_end = char_byte_index(text, caret_chars);
    let caret = 3i32
        .saturating_add(font.width(&text[..prefix_end]))
        .saturating_add(1);
    let slide = entry_slide(font, text, caret_chars, inside.width);
    let [ox, oy] = [inside.x.saturating_sub(left), inside.y.saturating_sub(top)];
    let at = [
        ox.saturating_add(3 - slide),
        oy.saturating_add((inside.height - line) / 2),
    ];
    let len = text.chars().count();
    if let Some((sel_start, sel_end)) = state.selection_in(len) {
        // 0x5f2107..0x5f21a0: draw prefix, then highlighted selection range
        // with LABEL background and ENTRY_FILL text, then suffix.
        let b0 = char_byte_index(text, sel_start);
        let b1 = char_byte_index(text, sel_end);
        let pre_w = font.width(&text[..b0]);
        let sel_w = font.width(&text[b0..b1]);
        font.draw(&mut under, &text[..b0], at, LABEL);
        under.fill(
            Rect::new(at[0].saturating_add(pre_w), at[1], sel_w.max(1), line),
            LABEL,
        );
        font.draw(
            &mut under,
            &text[b0..b1],
            [at[0].saturating_add(pre_w), at[1]],
            ENTRY_FILL,
        );
        font.draw(
            &mut under,
            &text[b1..],
            [at[0].saturating_add(pre_w).saturating_add(sel_w), at[1]],
            LABEL,
        );
    } else {
        font.draw(&mut under, text, at, LABEL);
    }
    if state.focused && state.caret_visible {
        let caret_x = ox.saturating_add(caret - slide);
        for y in at[1]..at[1].saturating_add(line) {
            under.blend(caret_x, y, LABEL, 255);
        }
    }
    for y in 0..end_y - top {
        for x in 0..end_x - left {
            if let Some(rgb) = under.pixel(x, y) {
                frame.blend(left + x, top + y, rgb, 255);
            }
        }
    }
}

/// Splits multiline `text` into wrapped `(char_start, char_end)` line ranges
/// (excluding explicit `'\n'` delimiters) that fit within `wrap_w` pixels.
pub(super) fn wrap_multiline_ranges(font: &Font, text: &str, wrap_w: i32) -> Vec<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let mut ranges = Vec::new();
    let mut start = 0;
    let max_w = wrap_w.max(1);
    while start <= chars.len() {
        let mut nl = start;
        while nl < chars.len() && chars[nl] != '\n' {
            nl += 1;
        }
        if start == nl {
            ranges.push((start, start));
        } else {
            let mut line_start = start;
            while line_start < nl {
                let mut line_end = line_start;
                let mut last_space = None;
                let mut width = 0i32;
                while line_end < nl {
                    let ch = chars[line_end];
                    let cw = font.width(&ch.to_string());
                    if line_end > line_start && width.saturating_add(cw) > max_w {
                        break;
                    }
                    width = width.saturating_add(cw);
                    line_end += 1;
                    if ch == ' ' {
                        last_space = Some(line_end);
                    }
                }
                if line_end < nl
                    && let Some(sp) = last_space
                    && sp > line_start
                {
                    line_end = sp;
                }
                ranges.push((line_start, line_end));
                line_start = line_end;
            }
        }
        if nl == chars.len() {
            break;
        }
        start = nl + 1;
    }
    if ranges.is_empty() {
        ranges.push((0, 0));
    }
    ranges
}

/// Finds the wrapped visual line index owning character offset `caret`,
/// honoring `preferred` at soft-wrap boundaries shared by two adjacent rows
/// (`0x5f2475..0x5f2522`, `0x5f29f2..0x5f2c13`).
pub(super) fn multiline_caret_line(
    lines: &[(usize, usize)],
    caret: usize,
    preferred: Option<usize>,
) -> usize {
    if let Some(pref) = preferred
        && let Some(&(c0, c1)) = lines.get(pref)
        && caret >= c0
        && caret <= c1
    {
        return pref;
    }
    for (idx, &(c0, c1)) in lines.iter().enumerate() {
        if caret >= c0 && caret <= c1 {
            if caret == c1 && lines.get(idx + 1).is_some_and(|&(nc0, _)| nc0 == c1) {
                return idx + 1;
            }
            return idx;
        }
    }
    lines.len().saturating_sub(1)
}

/// Computes the vertical pixel scroll offset for a multiline field given total
/// wrapped lines, caret row, line height, interior height, and optional
/// explicit top visual row (`scroll_row`).
pub(super) fn multiline_scroll_y(
    total_lines: usize,
    caret_line: usize,
    line_h: i32,
    inside_h: i32,
    scroll_row: Option<usize>,
) -> i32 {
    if let Some(row) = scroll_row {
        let visible_rows = ((inside_h - 2) / line_h.max(1)).max(1) as usize;
        let max_row = total_lines.saturating_sub(visible_rows);
        (row.min(max_row) as i32).saturating_mul(line_h.max(1))
    } else {
        ((caret_line as i32 + 1) * line_h + 2 - inside_h).max(0)
    }
}

/// Returns `(caret_line, total_lines, visible_rows)` for a multiline field,
/// using the exact same interior wrap geometry as [`draw_multiline_entry`].
pub(crate) fn multiline_caret_metrics(
    font: &Font,
    text: &str,
    field: Rect,
    state: &DialogState,
) -> (usize, usize, usize) {
    let inside_w = (field.width - 2).max(0);
    let inside_h = (field.height - 2).max(0);
    let line_h = font.line_height.max(1);
    let wrap_w = (inside_w - 6).max(16);
    let lines = wrap_multiline_ranges(font, text, wrap_w);
    let caret_chars = state.caret_in(text);
    let caret_line = multiline_caret_line(&lines, caret_chars, state.caret_line);
    let visible_rows = ((inside_h - 2) / line_h).max(1) as usize;
    (caret_line, lines.len(), visible_rows)
}

/// Draws a multiline `cTSWinTextEdit2` field (Lot Description on the edit-mode
/// Save Card, `0x50db98..0x50dc50`, `0x5f28b6..0x5f28f9`), wrapping lines
/// vertically inside `field` with vertical scrolling, selection highlighting,
/// and a blinking 1 px caret.
pub(crate) fn draw_multiline_entry(
    frame: &mut Frame,
    font: &Font,
    field: Rect,
    text: &str,
    state: &DialogState,
    [background, ink]: [[u8; 3]; 2],
    outline: bool,
) {
    frame.fill(field, background);
    let wide = i32::try_from(frame.width()).unwrap_or(i32::MAX);
    let high = i32::try_from(frame.height()).unwrap_or(i32::MAX);
    if outline && state.focused {
        let [right, bottom] = [
            field.x.saturating_add(field.width - 1),
            field.y.saturating_add(field.height - 1),
        ];
        let mut dot = |x: i32, y: i32| frame.blend(x, y, ink, 255);
        for x in field.x.max(0)..=right.min(wide) {
            dot(x, field.y);
            dot(x, bottom);
        }
        for y in field.y.max(0)..=bottom.min(high) {
            dot(field.x, y);
            dot(right, y);
        }
    }
    let inside = Rect::new(
        field.x.saturating_add(1),
        field.y.saturating_add(1),
        (field.width - 2).max(0),
        (field.height - 2).max(0),
    );
    let left = inside.x.max(0);
    let top = inside.y.max(0);
    let end_x = inside.x.saturating_add(inside.width).min(wide);
    let end_y = inside.y.saturating_add(inside.height).min(high);
    let (Ok(w), Ok(h)) = (u32::try_from(end_x - left), u32::try_from(end_y - top)) else {
        return;
    };
    if w == 0 || h == 0 {
        return;
    }
    let mut under = Frame::new(w, h, background);
    let line_h = font.line_height.max(1);
    let wrap_w = (inside.width - 6).max(16);
    let lines = wrap_multiline_ranges(font, text, wrap_w);
    let len = text.chars().count();
    let caret_chars = state.caret_in(text);
    let caret_line = multiline_caret_line(&lines, caret_chars, state.caret_line);
    let scroll_y = multiline_scroll_y(
        lines.len(),
        caret_line,
        line_h,
        inside.height,
        state.scroll_row,
    );
    let [ox, oy] = [inside.x.saturating_sub(left), inside.y.saturating_sub(top)];
    let selection = state.selection_in(len);
    for (idx, &(c0, c1)) in lines.iter().enumerate() {
        let y = oy
            .saturating_add(2)
            .saturating_add((idx as i32) * line_h)
            .saturating_sub(scroll_y);
        let b0 = char_byte_index(text, c0);
        let b1 = char_byte_index(text, c1);
        let slice = &text[b0..b1];
        let x0 = ox.saturating_add(3);
        if let Some((sel_s, sel_e)) = selection
            && sel_e > c0
            && sel_s < c1
        {
            let ls = sel_s.max(c0);
            let le = sel_e.min(c1);
            let bs = char_byte_index(text, ls);
            let be = char_byte_index(text, le);
            let pre_w = font.width(&text[b0..bs]);
            let sel_w = font.width(&text[bs..be]);
            font.draw(&mut under, &text[b0..bs], [x0, y], ink);
            under.fill(
                Rect::new(x0.saturating_add(pre_w), y, sel_w.max(1), line_h),
                ink,
            );
            font.draw(
                &mut under,
                &text[bs..be],
                [x0.saturating_add(pre_w), y],
                background,
            );
            font.draw(
                &mut under,
                &text[be..b1],
                [x0.saturating_add(pre_w).saturating_add(sel_w), y],
                ink,
            );
        } else {
            font.draw(&mut under, slice, [x0, y], ink);
        }
        if state.focused && state.caret_visible && idx == caret_line {
            let bc = char_byte_index(text, caret_chars.clamp(c0, c1));
            let caret_x = x0
                .saturating_add(font.width(&text[b0..bc]))
                .saturating_add(1);
            for cy in y..y.saturating_add(line_h) {
                under.blend(caret_x, cy, ink, 255);
            }
        }
    }
    for y in 0..end_y - top {
        for x in 0..end_x - left {
            if let Some(rgb) = under.pixel(x, y) {
                frame.blend(left + x, top + y, rgb, 255);
            }
        }
    }
}

/// What a press at `point` asks for: the answer of the button there (a
/// non-modal dialog's dismiss box answers with the first button). A
/// modal dialog stops presses everywhere else while it is shown; whether
/// a press elsewhere goes on to the game is the host's to decide
/// ([`Presentation::modal`]).
pub fn press(layout: &Layout, point: [i32; 2]) -> Option<Command> {
    press_with_state(layout, point, &DialogState::default())
}

/// Like [`press`], ignoring disabled buttons in `state`.
pub fn press_with_state(layout: &Layout, point: [i32; 2], state: &DialogState) -> Option<Command> {
    let button = layout
        .buttons
        .iter()
        .position(|r| r.contains(point[0], point[1]))?;
    if state.is_disabled(button) {
        return None;
    }
    Some(Command::AnswerDialog {
        caller: layout.caller,
        button: u8::try_from(button).ok()?,
    })
}
