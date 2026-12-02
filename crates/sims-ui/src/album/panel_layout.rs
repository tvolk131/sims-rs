//! The album dialog's layout and hit testing.

use super::*;

impl PhotoAlbumDialog {
    /// Computes responsive modal geometry inside a `screen_w × screen_h` frame.
    ///
    /// On viewports `>= 700×560`, anchors the modal to native `scrapback.bmp`
    /// (`700×560`) and places the 6 native Scrapbook buttons (`1201..=1206`) at
    /// their exact `UIText.iff STR# 144` pixel coordinates. On smaller viewports,
    /// falls back cleanly to the responsive 9-slice layout.
    pub fn layout(&self, screen_w: i32, screen_h: i32) -> AlbumLayout {
        if screen_w >= NATIVE_WIDTH && screen_h >= NATIVE_HEIGHT {
            let mx = (screen_w - NATIVE_WIDTH) / 2;
            let my = (screen_h - NATIVE_HEIGHT) / 2;
            let modal = Rect {
                x: mx,
                y: my,
                width: NATIVE_WIDTH,
                height: NATIVE_HEIGHT,
            };

            // Upper beveled frame interior inside `scrapback.bmp`: `(50, 18, 600, 402)`.
            let inner_x = mx + 58;
            let inner_right = mx + 642;
            let header_y = my + 24;
            let header_title = [inner_x, header_y + 4];
            let small_btn_h = 24;
            let page_counter = [inner_right - 84, header_y + 5];

            let content_top = header_y + small_btn_h + 8;
            let content_bottom = my + 412;
            let content_h = content_bottom - content_top;
            let photo_viewport = Rect {
                x: inner_x,
                y: content_top,
                width: 342,
                height: content_h,
            };

            let right_x = photo_viewport.x + photo_viewport.width + 12;
            let right_w = (inner_right - right_x).max(160);
            let title_label_pos = [right_x, content_top];
            let title_box = Rect {
                x: right_x,
                y: content_top + 16,
                width: right_w,
                height: 26,
            };
            let action_row_h = 26;
            let actions_top = content_bottom - action_row_h * 2 - 6;
            // The caption is native's text control in the well between
            // Previous and Next: `STR# 144` entry 15's origin and entry
            // 14's size (`0x52a8e9`, `0x52a921`, set at `0x52a96b` on
            // `+0xf8`), filled with the photo's text (`0x52b157`). Native
            // draws no label for it.
            let caption_box = Rect::new(mx + 90, my + 435, 520, 72);
            let caption_label_pos = [caption_box.x, caption_box.y];
            let half_w = (right_w - 6) / 2;
            let btn_move_earlier = Rect {
                x: right_x,
                y: actions_top,
                width: half_w,
                height: action_row_h,
            };
            let btn_move_later = Rect {
                x: right_x + half_w + 6,
                y: actions_top,
                width: right_w - half_w - 6,
                height: action_row_h,
            };
            let btn_save = Rect {
                x: right_x,
                y: actions_top + action_row_h + 6,
                width: right_w,
                height: action_row_h,
            };

            // Native `STR# 144` button positions over `scrapback.bmp` recesses:
            // First `(19, 442)` 38x47, Prev `(58, 442)` 29x47,
            // Next `(614, 442)` 28x46, Last `(643, 442)` 37x46,
            // Done `(129, 512)` 130x41, Delete `(442, 511)` 130x41.
            let btn_first = Rect::new(mx + 19, my + 442, 38, 47);
            let btn_prev = Rect::new(mx + 58, my + 442, 29, 47);
            let btn_next = Rect::new(mx + 614, my + 442, 28, 46);
            let btn_last = Rect::new(mx + 643, my + 442, 37, 46);
            let btn_done = Rect::new(mx + 129, my + 512, 130, 41);
            let btn_delete = Rect::new(mx + 442, my + 511, 130, 41);

            // Inline delete confirmation replaces `btn_delete` cleanly without overlapping `btn_done`,
            // sized wide enough (`300 px` text area) to display both `STR# 144[20]` title and the full
            // shipped `STR# 144[21]` body without clipping (`0x52b07a..0x52b091`).
            let confirm_bar = Rect::new(mx + 266, my + 511, 424, 41);
            let confirm_btn_w = 50;
            let btn_confirm_no = Rect::new(
                confirm_bar.x + confirm_bar.width - confirm_btn_w - 4,
                confirm_bar.y + 6,
                confirm_btn_w,
                confirm_bar.height - 12,
            );
            let btn_confirm_yes = Rect::new(
                btn_confirm_no.x - confirm_btn_w - 4,
                confirm_bar.y + 6,
                confirm_btn_w,
                confirm_bar.height - 12,
            );

            return AlbumLayout {
                modal,
                native_scrap: true,
                header_title,
                page_counter,
                photo_viewport,
                title_label_pos,
                title_box,
                caption_label_pos,
                caption_box,
                btn_move_earlier,
                btn_move_later,
                btn_delete,
                btn_save,
                btn_done,
                confirm_bar,
                btn_confirm_yes,
                btn_confirm_no,
                btn_first,
                btn_prev,
                btn_next,
                btn_last,
            };
        }

        let modal_w = (screen_w - 40).clamp(560, 720).min(screen_w.max(320));
        let modal_h = (screen_h - 32).clamp(420, 552).min(screen_h.max(240));
        let mx = (screen_w - modal_w) / 2;
        let my = (screen_h - modal_h) / 2;
        let modal = Rect {
            x: mx,
            y: my,
            width: modal_w,
            height: modal_h,
        };

        let pad = 16;
        let header_y = my + 14;
        let header_title = [mx + pad, header_y + 4];

        // Top-right: the page counter, then Done.
        let btn_h = 26;
        let btn_done = Rect {
            x: mx + modal_w - pad - 68,
            y: header_y,
            width: 68,
            height: btn_h,
        };
        let page_counter = [btn_done.x - 92, header_y + 6];

        // Main content area below the header
        let content_top = header_y + btn_h + 12;
        let content_bottom = my + modal_h - pad;
        let content_h = (content_bottom - content_top).max(120);

        // Left: photo viewport + page nav bar below it
        let nav_h = 26;
        let left_w = ((modal_w - pad * 2 - 14) * 56) / 100;
        let photo_viewport = Rect {
            x: mx + pad,
            y: content_top,
            width: left_w,
            height: (content_h - nav_h - 8).max(80),
        };
        let nav_y = photo_viewport.y + photo_viewport.height + 8;
        let nav_btn_w = 48;
        let nav_gap = 6;
        let nav_total = nav_btn_w * 4 + nav_gap * 3;
        let nav_x = photo_viewport.x + (photo_viewport.width - nav_total).max(0) / 2;
        let btn_first = Rect {
            x: nav_x,
            y: nav_y,
            width: nav_btn_w,
            height: nav_h,
        };
        let btn_prev = Rect {
            x: btn_first.x + nav_btn_w + nav_gap,
            y: nav_y,
            width: nav_btn_w,
            height: nav_h,
        };
        let btn_next = Rect {
            x: btn_prev.x + nav_btn_w + nav_gap,
            y: nav_y,
            width: nav_btn_w,
            height: nav_h,
        };
        let btn_last = Rect {
            x: btn_next.x + nav_btn_w + nav_gap,
            y: nav_y,
            width: nav_btn_w,
            height: nav_h,
        };

        // Right: title editor, wrapped caption editor, reorder/delete/save actions
        let right_x = photo_viewport.x + photo_viewport.width + 14;
        let right_w = (mx + modal_w - pad - right_x).max(160);
        let title_label_pos = [right_x, content_top];
        let title_box = Rect {
            x: right_x,
            y: content_top + 16,
            width: right_w,
            height: 26,
        };
        let caption_label_pos = [right_x, title_box.y + title_box.height + 8];
        let action_row_h = 26;
        let actions_top = content_bottom - action_row_h * 2 - 8;
        let caption_top = caption_label_pos[1] + 16;
        let caption_box = Rect {
            x: right_x,
            y: caption_top,
            width: right_w,
            height: (actions_top - 8 - caption_top).max(60),
        };

        // Row 1 of right-side actions: [Move <] [Move >]
        let half_w = (right_w - 6) / 2;
        let btn_move_earlier = Rect {
            x: right_x,
            y: actions_top,
            width: half_w,
            height: action_row_h,
        };
        let btn_move_later = Rect {
            x: right_x + half_w + 6,
            y: actions_top,
            width: right_w - half_w - 6,
            height: action_row_h,
        };

        // Row 2 of right-side actions: [Save] [Delete] (or inline confirm bar)
        let row2_y = actions_top + action_row_h + 8;
        let btn_save = Rect {
            x: right_x,
            y: row2_y,
            width: half_w,
            height: action_row_h,
        };
        let btn_delete = Rect {
            x: right_x + half_w + 6,
            y: row2_y,
            width: right_w - half_w - 6,
            height: action_row_h,
        };

        // Span full modal width inside padding so both `STR# 144[20]` title and
        // `STR# 144[21]` body fit on two lines without clipping even at 640×480.
        let confirm_bar_h = 40;
        let confirm_bar = Rect {
            x: mx + pad,
            y: content_bottom - confirm_bar_h,
            width: modal_w - pad * 2,
            height: confirm_bar_h,
        };
        let confirm_btn_w = 50;
        let btn_confirm_no = Rect {
            x: confirm_bar.x + confirm_bar.width - confirm_btn_w - 4,
            y: confirm_bar.y + 6,
            width: confirm_btn_w,
            height: confirm_bar.height - 12,
        };
        let btn_confirm_yes = Rect {
            x: btn_confirm_no.x - confirm_btn_w - 4,
            y: confirm_bar.y + 6,
            width: confirm_btn_w,
            height: confirm_bar.height - 12,
        };

        AlbumLayout {
            modal,
            native_scrap: false,
            header_title,
            page_counter,
            photo_viewport,
            title_label_pos,
            title_box,
            caption_label_pos,
            caption_box,
            btn_move_earlier,
            btn_move_later,
            btn_delete,
            btn_save,
            btn_done,
            confirm_bar,
            btn_confirm_yes,
            btn_confirm_no,
            btn_first,
            btn_prev,
            btn_next,
            btn_last,
        }
    }

    pub(super) fn hit_test(&self, layout: &AlbumLayout, pos: [i32; 2]) -> Option<ControlId> {
        if !layout.modal.contains(pos[0], pos[1]) {
            return None;
        }
        if layout.btn_done.contains(pos[0], pos[1]) {
            return Some(ControlId::Done);
        }
        if let Some(pending) = self.pending_delete {
            if layout.btn_confirm_yes.contains(pos[0], pos[1]) {
                return Some(ControlId::ConfirmDeleteYes(pending));
            }
            if layout.btn_confirm_no.contains(pos[0], pos[1]) {
                return Some(ControlId::ConfirmDeleteNo);
            }
            if layout.confirm_bar.contains(pos[0], pos[1]) {
                return None;
            }
        }
        if layout.btn_first.contains(pos[0], pos[1]) {
            return Some(ControlId::First);
        }
        if layout.btn_prev.contains(pos[0], pos[1]) {
            return Some(ControlId::Prev);
        }
        if layout.btn_next.contains(pos[0], pos[1]) {
            return Some(ControlId::Next);
        }
        if layout.btn_last.contains(pos[0], pos[1]) {
            return Some(ControlId::Last);
        }
        if layout.title_box.contains(pos[0], pos[1]) {
            return Some(ControlId::TitleBox);
        }
        if layout.caption_box.contains(pos[0], pos[1]) {
            return Some(ControlId::CaptionBox);
        }
        if let Some(pending) = self.pending_delete {
            if layout.btn_confirm_yes.contains(pos[0], pos[1]) {
                return Some(ControlId::ConfirmDeleteYes(pending));
            }
            if layout.btn_confirm_no.contains(pos[0], pos[1]) {
                return Some(ControlId::ConfirmDeleteNo);
            }
            if layout.native_scrap
                && let Some(id) = self.selected_id
                && layout.btn_save.contains(pos[0], pos[1])
            {
                return Some(ControlId::Save(id));
            }
        } else if let Some(id) = self.selected_id {
            if layout.btn_save.contains(pos[0], pos[1]) {
                return Some(ControlId::Save(id));
            }
            if layout.btn_delete.contains(pos[0], pos[1]) {
                return Some(ControlId::Delete(id));
            }
        }
        if let Some(id) = self.selected_id {
            if layout.btn_move_earlier.contains(pos[0], pos[1]) {
                return Some(ControlId::MoveEarlier(id));
            }
            if layout.btn_move_later.contains(pos[0], pos[1]) {
                return Some(ControlId::MoveLater(id));
            }
        }
        None
    }

    pub(super) fn control_enabled(&self, control: ControlId, snapshot: &AlbumSnapshot) -> bool {
        let len = snapshot.entries.len();
        let idx = self.selected_index(snapshot);
        match control {
            ControlId::Done => true,
            ControlId::First | ControlId::Prev => idx.is_some_and(|i| i > 0),
            ControlId::Next | ControlId::Last => idx.is_some_and(|i| i + 1 < len),
            ControlId::MoveEarlier(id) => {
                self.selected_id == Some(id) && idx.is_some_and(|i| i > 0)
            }
            ControlId::MoveLater(id) => {
                self.selected_id == Some(id) && idx.is_some_and(|i| i + 1 < len)
            }
            ControlId::Delete(id) => self.selected_id == Some(id) && idx.is_some(),
            ControlId::ConfirmDeleteYes(id) => {
                self.pending_delete == Some(id) && snapshot.entries.iter().any(|e| e.id == id)
            }
            ControlId::ConfirmDeleteNo => self.pending_delete.is_some(),
            ControlId::Save(id) => self.selected_id == Some(id) && self.dirty,
            ControlId::TitleBox | ControlId::CaptionBox => idx.is_some(),
        }
    }
}
