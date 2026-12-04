//! Drawing the album dialog: the photo, buttons, inputs and caption.

use super::*;

impl PhotoAlbumDialog {
    /// Renders the Photo Album modal into `frame`.
    pub fn draw(&mut self, frame: &mut Frame, snapshot: &AlbumSnapshot, art: &Art) {
        if !self.open {
            return;
        }
        self.sync_snapshot(snapshot);
        let layout = self.layout(frame.width() as i32, frame.height() as i32);
        // What is under the pointer now: a key (another photo, the delete
        // question) or a release that changed the page moves or replaces
        // the control under a still pointer, and a resize moves them all.
        if let Some(pos) = self.pointer {
            self.hovered = self.hit_test(&layout, pos);
        }

        // 1. Subtle modal backdrop dimming
        dim_backdrop(frame);

        // 2. Native `scrapback.bmp` (`1200`, 700x560) or 9-slice fallback (`3008`)
        if layout.native_scrap
            && let Some(scrap_bg) = art.image(SCRAP_BACK)
        {
            frame.draw_all(scrap_bg, [layout.modal.x, layout.modal.y]);
        } else if let Some(sheet) = art.image(BACKGROUND) {
            draw_nine_slice(frame, sheet, layout.modal);
        } else {
            frame.fill(layout.modal, DIALOG_FALLBACK_BG);
            draw_outline(frame, layout.modal, DIALOG_FALLBACK_BORDER);
        }

        // 3. Header: family title, page counter, top actions
        let header_text = if snapshot.family_name.is_empty() {
            self.strings.title.clone()
        } else {
            format!("{} - {}", snapshot.family_name, self.strings.title)
        };
        draw_text_clipped(
            frame,
            art.font(12).or_else(|| art.font(10)),
            layout.header_title[0],
            layout.header_title[1],
            (layout.page_counter[0] - layout.header_title[0] - 8).max(40),
            &header_text,
            TEXT_HOVER,
        );

        let counter_text = match self.selected_index(snapshot) {
            Some(i) => format!("{} / {}", i + 1, snapshot.entries.len()),
            None => "0 / 0".to_owned(),
        };
        draw_text(
            frame,
            art.font(10),
            layout.page_counter[0],
            layout.page_counter[1],
            &counter_text,
            TEXT_SELECTED,
        );

        if layout.native_scrap {
            self.draw_scrap_button(
                frame,
                art,
                SCRAP_DONE,
                layout.btn_done,
                Some(&self.strings.done),
                ControlId::Done,
                snapshot,
            );
        } else {
            self.draw_button(
                frame,
                art,
                layout.btn_done,
                &self.strings.done,
                ControlId::Done,
                snapshot,
            );
        }

        // 4. Full-size photo viewport
        frame.fill(layout.photo_viewport, PHOTO_MATTE_BG);
        draw_outline(frame, layout.photo_viewport, PHOTO_MATTE_BORDER);
        if let Some(idx) = self.selected_index(snapshot) {
            let entry = &snapshot.entries[idx];
            let inner = inset_rect(layout.photo_viewport, 4);
            if let Some(img) = &entry.image {
                blit_aspect_fit(frame, img, inner);
            } else {
                draw_centered_text(
                    frame,
                    art.font(10),
                    inner,
                    &self.strings.empty_caption,
                    TEXT_MUTED,
                );
            }
            if let Some(day) = entry.sim_day {
                let badge = format!("Day {day}");
                draw_text(
                    frame,
                    art.font(10),
                    layout.photo_viewport.x + 8,
                    layout.photo_viewport.y + layout.photo_viewport.height - 18,
                    &badge,
                    TEXT_WARNING,
                );
            }
        } else {
            draw_centered_text(
                frame,
                art.font(10),
                layout.photo_viewport,
                &self.strings.empty_album,
                TEXT_MUTED,
            );
        }

        // 5. Navigation buttons (`scraphome`/`scrapleft`/`scrapright`/`scrapend` in native mode)
        if layout.native_scrap {
            self.draw_scrap_button(
                frame,
                art,
                SCRAP_HOME,
                layout.btn_first,
                None,
                ControlId::First,
                snapshot,
            );
            self.draw_scrap_button(
                frame,
                art,
                SCRAP_LEFT,
                layout.btn_prev,
                None,
                ControlId::Prev,
                snapshot,
            );
            self.draw_scrap_button(
                frame,
                art,
                SCRAP_RIGHT,
                layout.btn_next,
                None,
                ControlId::Next,
                snapshot,
            );
            self.draw_scrap_button(
                frame,
                art,
                SCRAP_END,
                layout.btn_last,
                None,
                ControlId::Last,
                snapshot,
            );
        } else {
            self.draw_button(
                frame,
                art,
                layout.btn_first,
                "|<",
                ControlId::First,
                snapshot,
            );
            self.draw_button(frame, art, layout.btn_prev, "<", ControlId::Prev, snapshot);
            self.draw_button(frame, art, layout.btn_next, ">", ControlId::Next, snapshot);
            self.draw_button(frame, art, layout.btn_last, ">|", ControlId::Last, snapshot);
        }

        // 6. Title & wrapped caption editors (`cTSWinTextEdit2`)
        draw_text(
            frame,
            art.font(10),
            layout.title_label_pos[0],
            layout.title_label_pos[1],
            &self.strings.title_label,
            TEXT_NORMAL,
        );
        self.draw_single_line_input(
            frame,
            art.font(10),
            layout.title_box,
            &self.draft_title,
            self.title_cursor,
            self.focus == Some(EditFocus::Title),
            self.selected_id.is_some(),
        );

        if !layout.native_scrap {
            draw_text(
                frame,
                art.font(10),
                layout.caption_label_pos[0],
                layout.caption_label_pos[1],
                &self.strings.caption_label,
                TEXT_NORMAL,
            );
        }
        self.draw_multiline_caption(
            frame,
            art.font(10),
            layout.caption_box,
            self.focus == Some(EditFocus::Caption),
            self.selected_id.is_some(),
        );

        // 7. Reorder, Save, Delete / inline confirmation bar
        let selected_id = self.selected_id.unwrap_or(PhotoId(0));
        self.draw_button(
            frame,
            art,
            layout.btn_move_earlier,
            &self.strings.move_earlier,
            ControlId::MoveEarlier(selected_id),
            snapshot,
        );
        self.draw_button(
            frame,
            art,
            layout.btn_move_later,
            &self.strings.move_later,
            ControlId::MoveLater(selected_id),
            snapshot,
        );

        if layout.native_scrap {
            self.draw_button(
                frame,
                art,
                layout.btn_save,
                &self.strings.save,
                ControlId::Save(selected_id),
                snapshot,
            );
            if let Some(pending) = self.pending_delete {
                frame.fill(layout.confirm_bar, CONFIRM_BG);
                draw_outline(frame, layout.confirm_bar, CONFIRM_BORDER);
                let text_w = (layout.btn_confirm_yes.x - layout.confirm_bar.x - 12).max(20);
                draw_text_clipped(
                    frame,
                    art.font(10),
                    layout.confirm_bar.x + 8,
                    layout.confirm_bar.y + 5,
                    text_w,
                    &self.strings.delete_confirm_title,
                    TEXT_WARNING,
                );
                draw_text_clipped(
                    frame,
                    art.font(9),
                    layout.confirm_bar.x + 8,
                    layout.confirm_bar.y + 21,
                    text_w,
                    &self.strings.delete_confirm_body,
                    TEXT_NORMAL,
                );
                self.draw_button(
                    frame,
                    art,
                    layout.btn_confirm_yes,
                    &self.strings.confirm_yes,
                    ControlId::ConfirmDeleteYes(pending),
                    snapshot,
                );
                self.draw_button(
                    frame,
                    art,
                    layout.btn_confirm_no,
                    &self.strings.confirm_no,
                    ControlId::ConfirmDeleteNo,
                    snapshot,
                );
            } else {
                self.draw_scrap_button(
                    frame,
                    art,
                    SCRAP_DELETE,
                    layout.btn_delete,
                    Some(&self.strings.delete),
                    ControlId::Delete(selected_id),
                    snapshot,
                );
            }
        } else if let Some(pending) = self.pending_delete {
            frame.fill(layout.confirm_bar, CONFIRM_BG);
            draw_outline(frame, layout.confirm_bar, CONFIRM_BORDER);
            let text_w = (layout.btn_confirm_yes.x - layout.confirm_bar.x - 12).max(20);
            draw_text_clipped(
                frame,
                art.font(10),
                layout.confirm_bar.x + 8,
                layout.confirm_bar.y + 5,
                text_w,
                &self.strings.delete_confirm_title,
                TEXT_WARNING,
            );
            draw_text_clipped(
                frame,
                art.font(9),
                layout.confirm_bar.x + 8,
                layout.confirm_bar.y + 21,
                text_w,
                &self.strings.delete_confirm_body,
                TEXT_NORMAL,
            );
            self.draw_button(
                frame,
                art,
                layout.btn_confirm_yes,
                &self.strings.confirm_yes,
                ControlId::ConfirmDeleteYes(pending),
                snapshot,
            );
            self.draw_button(
                frame,
                art,
                layout.btn_confirm_no,
                &self.strings.confirm_no,
                ControlId::ConfirmDeleteNo,
                snapshot,
            );
        } else {
            self.draw_button(
                frame,
                art,
                layout.btn_save,
                &self.strings.save,
                ControlId::Save(selected_id),
                snapshot,
            );
            self.draw_button(
                frame,
                art,
                layout.btn_delete,
                &self.strings.delete,
                ControlId::Delete(selected_id),
                snapshot,
            );
        }

        // 8. Hover tooltip
        if let (Some(pos), Some(ctrl)) = (self.pointer, self.hovered)
            && let Some(tip) = self.tooltip_for(ctrl)
        {
            draw_tooltip(frame, art, tip, [pos[0] + 12, pos[1] + 16]);
        }
    }

    fn tooltip_for(&self, ctrl: ControlId) -> Option<&str> {
        match ctrl {
            ControlId::Done => Some(&self.strings.done_tooltip),
            ControlId::Delete(_) => Some(&self.strings.delete_tooltip),
            ControlId::First => Some(&self.strings.first_tooltip),
            ControlId::Prev => Some(&self.strings.prev_tooltip),
            ControlId::Next => Some(&self.strings.next_tooltip),
            ControlId::Last => Some(&self.strings.last_tooltip),
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_scrap_button(
        &self,
        frame: &mut Frame,
        art: &Art,
        art_id: i32,
        rect: Rect,
        label: Option<&str>,
        control: ControlId,
        snapshot: &AlbumSnapshot,
    ) {
        let enabled = self.control_enabled(control, snapshot);
        let pressed = enabled && self.pressed == Some(control) && self.hovered == Some(control);
        let hovered = enabled && self.hovered == Some(control);
        let (cell_idx, text_color) = if !enabled {
            (3, TEXT_DISABLED)
        } else if pressed {
            (1, TEXT_SELECTED)
        } else if hovered {
            (2, TEXT_HOVER)
        } else {
            (0, TEXT_NORMAL)
        };
        if let Some(sheet) = art.image(art_id)
            && sheet.width >= 4
            && sheet.height > 0
        {
            let cell_w = (sheet.width / 4) as i32;
            let cell_h = sheet.height as i32;
            let src = Rect::new(cell_w * cell_idx, 0, cell_w, cell_h);
            frame.draw(sheet, src, [rect.x, rect.y]);
            if let Some(text) = label {
                draw_centered_text(
                    frame,
                    art.font(12).or_else(|| art.font(10)),
                    rect,
                    text,
                    text_color,
                );
            }
        } else {
            let fallback = label.unwrap_or(match control {
                ControlId::First => "|<",
                ControlId::Prev => "<",
                ControlId::Next => ">",
                ControlId::Last => ">|",
                _ => "",
            });
            self.draw_button(frame, art, rect, fallback, control, snapshot);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_button(
        &self,
        frame: &mut Frame,
        art: &Art,
        rect: Rect,
        label: &str,
        control: ControlId,
        snapshot: &AlbumSnapshot,
    ) {
        let enabled = self.control_enabled(control, snapshot);
        let pressed = enabled && self.pressed == Some(control) && self.hovered == Some(control);
        let hovered = enabled && self.hovered == Some(control);
        let (cell_idx, text_color) = if !enabled {
            (3, TEXT_DISABLED)
        } else if pressed {
            (1, TEXT_SELECTED)
        } else if hovered {
            (2, TEXT_HOVER)
        } else {
            (0, TEXT_NORMAL)
        };

        if let Some(sheet) = art.image(BUTTON) {
            draw_win_btn_scaled(frame, sheet, cell_idx, rect);
        } else {
            let bg = match cell_idx {
                1 => [34, 62, 148],
                2 => [42, 74, 166],
                3 => [18, 28, 72],
                _ => [28, 48, 126],
            };
            frame.fill(rect, bg);
            draw_outline(frame, rect, DIALOG_FALLBACK_BORDER);
        }

        draw_centered_text(frame, art.font(10), rect, label, text_color);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_single_line_input(
        &self,
        frame: &mut Frame,
        font: Option<&Font>,
        rect: Rect,
        text: &str,
        cursor: usize,
        focused: bool,
        enabled: bool,
    ) {
        frame.fill(rect, ENTRY_FILL);
        draw_outline(
            frame,
            rect,
            if focused {
                ENTRY_FOCUS_BORDER
            } else {
                ENTRY_BORDER
            },
        );

        let inner_w = (rect.width - 10).max(8);
        let color = if enabled { TEXT_HOVER } else { TEXT_DISABLED };
        let text_y = rect.y + (rect.height - font_line_height(font)) / 2;
        draw_text_clipped(frame, font, rect.x + 5, text_y, inner_w, text, color);

        if focused && enabled && self.caret_visible() {
            let prefix = &text[..cursor.min(text.len())];
            let caret_x = (rect.x + 5 + measure_text(font, prefix)).min(rect.x + rect.width - 4);
            frame.fill(
                Rect {
                    x: caret_x,
                    y: rect.y + 4,
                    width: 1,
                    height: (rect.height - 8).max(4),
                },
                TEXT_SELECTED,
            );
        }
    }

    fn draw_multiline_caption(
        &self,
        frame: &mut Frame,
        font: Option<&Font>,
        rect: Rect,
        focused: bool,
        enabled: bool,
    ) {
        frame.fill(rect, ENTRY_FILL);
        draw_outline(
            frame,
            rect,
            if focused {
                ENTRY_FOCUS_BORDER
            } else {
                ENTRY_BORDER
            },
        );

        let line_h = font_line_height(font) + 2;
        let max_w = (rect.width - 12).max(24);
        let visible = caption_visible_lines(&rect, font);

        if !enabled {
            return;
        }
        if self.draft_caption.is_empty() && !focused {
            draw_text_clipped(
                frame,
                font,
                rect.x + 6,
                rect.y + 5,
                max_w,
                &self.strings.empty_caption,
                TEXT_MUTED,
            );
            return;
        }

        let lines = wrap_text_ranges(&self.draft_caption, font, max_w);
        let color = if enabled { TEXT_HOVER } else { TEXT_DISABLED };
        for (row, line) in lines
            .iter()
            .skip(self.caption_scroll_line)
            .take(visible)
            .enumerate()
        {
            let slice = &self.draft_caption[line.start..line.end];
            let y = rect.y + 5 + (row as i32) * line_h;
            draw_text_clipped(frame, font, rect.x + 6, y, max_w, slice, color);
        }

        if focused && enabled && self.caret_visible() {
            let (caret_line, _) = locate_cursor(&lines, self.caption_cursor);
            if caret_line >= self.caption_scroll_line
                && caret_line < self.caption_scroll_line + visible
                && let Some(line) = lines.get(caret_line)
            {
                let clamped = self.caption_cursor.clamp(line.start, line.end);
                let prefix = &self.draft_caption[line.start..clamped];
                let caret_x =
                    (rect.x + 6 + measure_text(font, prefix)).min(rect.x + rect.width - 4);
                let caret_y =
                    rect.y + 5 + ((caret_line - self.caption_scroll_line) as i32) * line_h;
                frame.fill(
                    Rect {
                        x: caret_x,
                        y: caret_y,
                        width: 1,
                        height: (line_h - 2).max(8),
                    },
                    TEXT_SELECTED,
                );
            }
        }
    }

    fn caret_visible(&self) -> bool {
        (self.blink_us / CARET_BLINK_US).is_multiple_of(2)
    }
}

fn inset_rect(r: Rect, inset: i32) -> Rect {
    Rect {
        x: r.x + inset,
        y: r.y + inset,
        width: (r.width - inset * 2).max(1),
        height: (r.height - inset * 2).max(1),
    }
}

/// Dims the existing frame pixels behind the modal.
fn dim_backdrop(frame: &mut Frame) {
    let w = frame.width() as i32;
    let h = frame.height() as i32;
    for y in 0..h {
        for x in 0..w {
            frame.blend(x, y, [0, 0, 0], 102);
        }
    }
}

/// Draws one cell of the 4-cell `WinBtn.bmp` (`17`) scaled into `dest`.
fn draw_win_btn_scaled(frame: &mut Frame, sheet: &Image, cell_idx: usize, dest: Rect) {
    let cell_w = (sheet.width / 4) as i32;
    let cell_h = sheet.height as i32;
    if cell_w <= 0 || cell_h <= 0 || dest.width <= 0 || dest.height <= 0 {
        return;
    }
    let src_x0 = (cell_idx.min(3) as u32) * (cell_w as u32);
    let fw = frame.width() as i32;
    let fh = frame.height() as i32;
    for dy in 0..dest.height {
        let py = dest.y + dy;
        if py < 0 || py >= fh {
            continue;
        }
        let sy = ((i64::from(dy) * i64::from(cell_h)) / i64::from(dest.height)) as u32;
        for dx in 0..dest.width {
            let px = dest.x + dx;
            if px < 0 || px >= fw {
                continue;
            }
            let sx = src_x0 + ((i64::from(dx) * i64::from(cell_w)) / i64::from(dest.width)) as u32;
            if let Some([r, g, b, a]) = sheet.pixel(sx, sy)
                && a != 0
            {
                frame.blend(px, py, [r, g, b], a);
            }
        }
    }
}

/// Blits `image` centered and aspect-preserving inside `dest` using nearest-neighbor sampling.
fn blit_aspect_fit(frame: &mut Frame, image: &Image, dest: Rect) {
    if image.width == 0 || image.height == 0 || dest.width <= 0 || dest.height <= 0 {
        return;
    }
    let iw = i64::from(image.width);
    let ih = i64::from(image.height);
    let dw = i64::from(dest.width);
    let dh = i64::from(dest.height);
    let (fit_w, fit_h) = if iw * dh >= ih * dw {
        (dw, ((ih * dw) / iw).max(1))
    } else {
        (((iw * dh) / ih).max(1), dh)
    };
    let ox = dest.x + ((dw - fit_w) / 2) as i32;
    let oy = dest.y + ((dh - fit_h) / 2) as i32;
    let fw = frame.width() as i32;
    let fh = frame.height() as i32;

    for dy in 0..fit_h as i32 {
        let py = oy + dy;
        if py < 0 || py >= fh {
            continue;
        }
        let sy = ((i64::from(dy) * ih) / fit_h).min(ih - 1) as u32;
        for dx in 0..fit_w as i32 {
            let px = ox + dx;
            if px < 0 || px >= fw {
                continue;
            }
            let sx = ((i64::from(dx) * iw) / fit_w).min(iw - 1) as u32;
            if let Some([r, g, b, a]) = image.pixel(sx, sy)
                && a != 0
            {
                frame.blend(px, py, [r, g, b], a);
            }
        }
    }
}
