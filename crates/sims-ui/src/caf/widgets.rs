//! Drawing confirmations, buttons, tooltips, text boxes, wells and bars.

use super::*;

impl CafController {
    pub(super) fn draw_confirm(
        &self,
        frame: &mut Frame,
        art: &Art,
        layout: &CafLayout,
        kind: ConfirmKind,
    ) {
        let formatted_personality_body;
        let (title, body, primary_label, secondary_label) = match kind {
            ConfirmKind::DeleteSim(_) => (
                &self.texts.confirm_delete_title,
                self.texts.confirm_delete_body.as_str(),
                &self.texts.btn_yes,
                &self.texts.btn_no,
            ),
            ConfirmKind::CancelFamily => (
                &self.texts.confirm_cancel_title,
                self.texts.confirm_cancel_body.as_str(),
                // `cWinDesignFamily` `0x54978b`: `push 1` (OK/Cancel).
                &self.texts.btn_ok,
                &self.texts.btn_cancel,
            ),
            ConfirmKind::FinishFamily => (
                &self.texts.confirm_finish_title,
                self.texts.confirm_finish_body.as_str(),
                &self.texts.btn_ok,
                &self.texts.btn_cancel,
            ),
            ConfirmKind::MorePersonality => {
                // `cWinDesignCharacter` `0x546ef1`: formats `%s` with Sim's first name.
                let body_str = if self.texts.confirm_personality_body.contains("%s") {
                    let first = self
                        .editing_sim
                        .as_ref()
                        .map_or("", |(_, s)| s.first_name.trim());
                    formatted_personality_body =
                        self.texts.confirm_personality_body.replacen("%s", first, 1);
                    formatted_personality_body.as_str()
                } else {
                    self.texts.confirm_personality_body.as_str()
                };
                (
                    &self.texts.confirm_personality_title,
                    body_str,
                    &self.texts.btn_yes,
                    &self.texts.btn_no,
                )
            }
        };

        if let Some(sheet) = art.image(dialog::BACKGROUND) {
            dialog::draw_nine_slice(frame, sheet, layout.dialog_rect);
        } else {
            frame.fill(layout.dialog_rect, ENTRY_FILL);
            draw_outline(frame, layout.dialog_rect, WELL_BORDER);
        }

        if let Some(font) = art.font(12).or_else(|| art.font(11)) {
            let pad_x = (layout.dialog_rect.width / 20).clamp(6, 18);
            let mut y = layout.dialog_rect.y + (layout.dialog_rect.height / 10).clamp(6, 18);
            let body_bottom = layout.dialog_primary.y - 4;
            if y + font.line_height <= body_bottom {
                font.draw(frame, title, [layout.dialog_rect.x + pad_x, y], LABEL);
                y += font.line_height + (layout.dialog_rect.height / 18).clamp(4, 10);
            }

            let max_w = (layout.dialog_rect.width - pad_x * 2).max(20);
            for line in font.break_lines(body, max_w) {
                if y + font.line_height > body_bottom {
                    break;
                }
                let lw = font.width(&line);
                let lx = layout.dialog_rect.x + (layout.dialog_rect.width - lw) / 2;
                font.draw(frame, &line, [lx, y], LABEL);
                y += font.line_height + 2;
            }
        }

        self.draw_dialog_button(
            frame,
            art,
            layout.dialog_primary,
            ControlId::DialogPrimary,
            primary_label,
        );
        self.draw_dialog_button(
            frame,
            art,
            layout.dialog_secondary,
            ControlId::DialogSecondary,
            secondary_label,
        );
    }

    fn draw_dialog_button(
        &self,
        frame: &mut Frame,
        art: &Art,
        rect: Rect,
        id_: ControlId,
        label: &str,
    ) {
        let cell = if self.pressed == Some(id_) {
            1
        } else if self.hovered == Some(id_) {
            2
        } else {
            0
        };
        if let Some(img) = art.cell(dialog::BUTTON, 4, cell) {
            draw_scaled_or_direct(frame, &img, rect, true);
        } else {
            frame.fill(rect, FALLBACK_BTN_BG);
            draw_outline(frame, rect, WELL_BORDER);
        }
        if let Some(font) = art.font(12).or_else(|| art.font(11)) {
            let color = match cell {
                1 => BUTTON_PRESSED,
                2 => BUTTON_HOVER,
                _ => LABEL,
            };
            let tw = font.width(label);
            font.draw(
                frame,
                label,
                [
                    rect.x + (rect.width - tw) / 2,
                    rect.y + (rect.height - font.line_height) / 2,
                ],
                color,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_strip_button(
        &self,
        frame: &mut Frame,
        art: &Art,
        res_id: i32,
        cells: u32,
        rect: Rect,
        ctrl: ControlId,
        enabled: bool,
        selected: bool,
        compact: bool,
    ) {
        let cell = if !enabled {
            3.min(cells.saturating_sub(1))
        } else if selected || self.pressed == Some(ctrl) {
            1
        } else if self.hovered == Some(ctrl) {
            2
        } else {
            0
        };
        if let Some(img) = art.cell(res_id, cells, cell) {
            draw_scaled_or_direct(frame, &img, rect, compact);
        } else {
            frame.fill(
                rect,
                if enabled {
                    FALLBACK_BTN_BG
                } else {
                    FALLBACK_BTN_DISABLED
                },
            );
            draw_outline(
                frame,
                rect,
                if selected {
                    PORTRAIT_SELECTED
                } else {
                    WELL_BORDER
                },
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_labeled_pill_button(
        &self,
        frame: &mut Frame,
        art: &Art,
        res_id: i32,
        cells: u32,
        rect: Rect,
        ctrl: ControlId,
        enabled: bool,
        label: &str,
        compact: bool,
    ) {
        let cell = if !enabled {
            3.min(cells.saturating_sub(1))
        } else if self.pressed == Some(ctrl) {
            1
        } else if self.hovered == Some(ctrl) {
            2
        } else {
            0
        };
        if let Some(img) = art.cell(dialog::BUTTON, 4, cell.min(3)) {
            draw_scaled_or_direct(frame, &img, rect, true);
        } else if let Some(img) = art.cell(res_id, cells, cell) {
            draw_scaled_or_direct(frame, &img, rect, compact);
        } else {
            frame.fill(
                rect,
                if enabled {
                    FALLBACK_BTN_BG
                } else {
                    FALLBACK_BTN_DISABLED
                },
            );
            draw_outline(frame, rect, WELL_BORDER);
        }
        if let Some(font) = art.font(12).or_else(|| art.font(11)) {
            let color = if !enabled {
                BUTTON_DISABLED
            } else if self.pressed == Some(ctrl) {
                BUTTON_PRESSED
            } else if self.hovered == Some(ctrl) {
                BUTTON_HOVER
            } else {
                LABEL
            };
            let tw = font.width(label);
            font.draw(
                frame,
                label,
                [
                    rect.x + (rect.width - tw) / 2,
                    rect.y + (rect.height - font.line_height) / 2,
                ],
                color,
            );
        }
    }

    pub(super) fn draw_tooltip(&self, frame: &mut Frame, art: &Art, layout: &CafLayout, tip: &str) {
        let Some(font) = art.font(10).or_else(|| art.font(11)) else {
            return;
        };
        let tw = font.width(tip);
        let box_w = tw + 12;
        let box_h = font.line_height + 8;
        let bx = (layout.canvas.x + (layout.canvas.width - box_w) / 2).max(layout.canvas.x + 4);
        let by = (layout.canvas.y + layout.canvas.height - box_h - 6).max(layout.canvas.y + 4);
        let rect = Rect::new(bx, by, box_w, box_h);
        frame.fill(rect, TOOLTIP_BG);
        draw_outline(frame, rect, TOOLTIP_BORDER);
        font.draw(frame, tip, [rect.x + 6, rect.y + 4], LABEL);
    }
}

pub(super) fn draw_well(frame: &mut Frame, rect: Rect, focused: bool) {
    frame.fill(rect, ENTRY_FILL);
    draw_outline(
        frame,
        rect,
        if focused { FOCUS_BORDER } else { WELL_BORDER },
    );
}

pub(super) fn draw_outline(frame: &mut Frame, rect: Rect, rgb: [u8; 3]) {
    if rect.width <= 0 || rect.height <= 0 {
        return;
    }
    frame.fill(Rect::new(rect.x, rect.y, rect.width, 1), rgb);
    frame.fill(
        Rect::new(rect.x, rect.y + rect.height - 1, rect.width, 1),
        rgb,
    );
    frame.fill(Rect::new(rect.x, rect.y, 1, rect.height), rgb);
    frame.fill(
        Rect::new(rect.x + rect.width - 1, rect.y, 1, rect.height),
        rgb,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_text_box(
    frame: &mut Frame,
    font: Option<&Font>,
    rect: Rect,
    text: &str,
    focused: bool,
    state: &TextFieldState,
    multiline: bool,
    paint_well: bool,
) {
    if paint_well {
        draw_well(frame, rect, focused);
    }
    let Some(font) = font else {
        return;
    };
    let inside = Rect::new(
        rect.x.saturating_add(1),
        rect.y.saturating_add(1),
        (rect.width - 2).max(0),
        (rect.height - 2).max(0),
    );
    let (Ok(w), Ok(h)) = (u32::try_from(inside.width), u32::try_from(inside.height)) else {
        return;
    };
    if w == 0 || h == 0 {
        return;
    }

    let mut scratch = Frame::new(w, h, ENTRY_FILL);
    if !paint_well {
        for dy in 0..h {
            let fy = inside.y.saturating_add(dy as i32);
            for dx in 0..w {
                if let Some(bg) = frame.pixel(inside.x.saturating_add(dx as i32), fy) {
                    scratch.blend(dx as i32, dy as i32, bg, 255);
                }
            }
        }
    }
    let pad = 5.min(inside.width / 4);
    let inner_w = (inside.width - pad * 2).max(1);

    if !multiline {
        let y = (inside.height - font.line_height) / 2;
        let caret_chars = state.caret.min(text.chars().count());
        let prefix_byte = char_byte_index(text, caret_chars);
        let caret_px = font.width(&text[..prefix_byte]);
        let scroll = if focused {
            (caret_px + 2 - inner_w).max(0)
        } else {
            0
        };
        let draw_x = pad - scroll;
        font.draw(&mut scratch, text, [draw_x, y], LABEL);
        if focused && state.caret_visible {
            let cx = (draw_x + caret_px).clamp(0, inside.width - 1);
            scratch.fill(
                Rect::new(cx, y.max(0), 1, font.line_height.clamp(1, inside.height)),
                LABEL,
            );
        }
    } else {
        let lines = font.break_lines(text, inner_w);
        let mut y = 3;
        let max_y = inside.height - font.line_height - 1;
        let mut last_line_w = 0;
        let mut last_y = y;
        for line in &lines {
            if y > max_y {
                break;
            }
            font.draw(&mut scratch, line, [pad, y], LABEL);
            last_line_w = font.width(line);
            last_y = y;
            y += font.line_height + 2;
        }
        if focused && state.caret_visible && inside.width > 0 {
            let cx = (pad + last_line_w).clamp(0, inside.width - 1);
            scratch.fill(
                Rect::new(
                    cx,
                    last_y.clamp(0, inside.height - 1),
                    1,
                    font.line_height.clamp(1, inside.height),
                ),
                LABEL,
            );
        }
    }

    for dy in 0..h {
        let fy = inside.y.saturating_add(dy as i32);
        for dx in 0..w {
            if let Some(px) = scratch.pixel(dx as i32, dy as i32) {
                frame.blend(inside.x.saturating_add(dx as i32), fy, px, 255);
            }
        }
    }
}

/// Draws the remaining 25-point personality bar matching `cWinDesignCharacter`
/// `0x546dc6..0x546df4`: `remaining * 6` source pixels (clamped to `149`,
/// the native width of `CACPointRemainingBars.bmp`), scaled proportionally in
/// compact viewports.
pub(super) fn draw_remaining_points_bar(
    frame: &mut Frame,
    art: Option<&Image>,
    rect: Rect,
    remaining: u8,
) {
    if rect.width <= 0 || rect.height <= 0 {
        return;
    }
    let remaining = remaining.min(PERSONALITY_BUDGET);
    if let Some(img) = art {
        let img_w = i32::try_from(img.width).unwrap_or(0);
        let img_h = i32::try_from(img.height).unwrap_or(0);
        if img_w <= 0 || img_h <= 0 {
            return;
        }
        let img_lit_w = (i32::from(remaining) * 6).min(img_w);
        let lit_w = if rect.width == img_w {
            img_lit_w
        } else {
            (i64::from(rect.width) * i64::from(img_lit_w) / i64::from(img_w)) as i32
        };
        if img_lit_w > 0 && lit_w > 0 {
            draw_scaled_subimage(
                frame,
                img,
                Rect::new(0, 0, img_lit_w, img_h),
                Rect::new(rect.x, rect.y, lit_w, rect.height),
            );
        }
    } else {
        draw_pip_fallback(frame, rect, remaining, PERSONALITY_BUDGET);
    }
}

pub(super) fn draw_personality_bar(
    frame: &mut Frame,
    art: Option<&Image>,
    rect: Rect,
    filled: u8,
    total: u8,
) {
    if total == 0 || rect.width <= 0 || rect.height <= 0 {
        return;
    }
    let filled = filled.min(total);
    let lit_w = (i64::from(rect.width) * i64::from(filled) / i64::from(total)) as i32;

    if let Some(img) = art {
        let img_lit_w = (i64::from(img.width) * i64::from(filled) / i64::from(total)) as i32;
        if img_lit_w > 0 && lit_w > 0 {
            draw_scaled_subimage(
                frame,
                img,
                Rect::new(0, 0, img_lit_w, i32::try_from(img.height).unwrap_or(0)),
                Rect::new(rect.x, rect.y, lit_w, rect.height),
            );
        }
    } else {
        draw_pip_fallback(frame, rect, filled, total);
    }
}

fn draw_pip_fallback(frame: &mut Frame, rect: Rect, filled: u8, total: u8) {
    if total == 0 || rect.width <= 0 || rect.height <= 0 {
        return;
    }
    for i in 0..total {
        let x0 = rect.x + (i64::from(rect.width) * i64::from(i) / i64::from(total)) as i32;
        let x1 = rect.x + (i64::from(rect.width) * i64::from(i + 1) / i64::from(total)) as i32;
        let w = (x1 - x0 - 1).max(1);
        let color = if i < filled { LED_LIT } else { LED_DIM };
        frame.fill(
            Rect::new(x0, rect.y + 1, w, (rect.height - 2).max(1)),
            color,
        );
    }
}

pub(super) fn draw_scaled_or_direct(frame: &mut Frame, img: &Image, dst: Rect, allow_scale: bool) {
    if !allow_scale
        && i32::try_from(img.width).ok() == Some(dst.width)
        && i32::try_from(img.height).ok() == Some(dst.height)
    {
        frame.draw_all(img, [dst.x, dst.y]);
        return;
    }
    draw_scaled_subimage(
        frame,
        img,
        Rect::new(
            0,
            0,
            i32::try_from(img.width).unwrap_or(0),
            i32::try_from(img.height).unwrap_or(0),
        ),
        dst,
    );
}

fn draw_scaled_subimage(frame: &mut Frame, img: &Image, src: Rect, dst: Rect) {
    if src.width <= 0 || src.height <= 0 || dst.width <= 0 || dst.height <= 0 {
        return;
    }
    let fw = i32::try_from(frame.width()).unwrap_or(0);
    let fh = i32::try_from(frame.height()).unwrap_or(0);
    let y_start = 0.max(-dst.y);
    let y_end = dst.height.min(fh - dst.y);
    let x_start = 0.max(-dst.x);
    let x_end = dst.width.min(fw - dst.x);
    for dy in y_start..y_end {
        let sy = src.y + (i64::from(dy) * i64::from(src.height) / i64::from(dst.height)) as i32;
        let Ok(sy_u) = u32::try_from(sy) else {
            continue;
        };
        for dx in x_start..x_end {
            let sx = src.x + (i64::from(dx) * i64::from(src.width) / i64::from(dst.width)) as i32;
            let Ok(sx_u) = u32::try_from(sx) else {
                continue;
            };
            if let Some([r, g, b, a]) = img.pixel(sx_u, sy_u) {
                frame.blend(dst.x + dx, dst.y + dy, [r, g, b], a);
            }
        }
    }
}
