//! The co-op overlay buttons, the co-op Buy preview, the plumb bob diamond, and the requests the host has yet to take.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CoopOverlayAction {
    OpenLobby,
    CopyTicket,
    Leave,
}

#[derive(Debug, Default)]
pub(super) struct CoopOverlayButtons {
    pub(super) lobby_rect: Option<sims_ui::frame::Rect>,
    copy_rect: Option<sims_ui::frame::Rect>,
    pub(super) leave_rect: Option<sims_ui::frame::Rect>,
    pressed: Option<CoopOverlayAction>,
    pub(super) copied_flash: bool,
}

impl CoopOverlayButtons {
    pub(super) fn clear_rects(&mut self) {
        self.lobby_rect = None;
        self.copy_rect = None;
        self.leave_rect = None;
        self.pressed = None;
    }

    pub(super) fn hit(&self, point: [i32; 2]) -> Option<CoopOverlayAction> {
        if self
            .lobby_rect
            .is_some_and(|r| r.contains(point[0], point[1]))
        {
            return Some(CoopOverlayAction::OpenLobby);
        }
        if self
            .copy_rect
            .is_some_and(|r| r.contains(point[0], point[1]))
        {
            return Some(CoopOverlayAction::CopyTicket);
        }
        if self
            .leave_rect
            .is_some_and(|r| r.contains(point[0], point[1]))
        {
            return Some(CoopOverlayAction::Leave);
        }
        None
    }

    pub(super) fn contains(&self, point: [i32; 2]) -> bool {
        self.hit(point).is_some()
    }

    pub(super) fn has_capture(&self) -> bool {
        self.pressed.is_some()
    }

    pub(super) fn press(&mut self, point: [i32; 2]) -> bool {
        let hit = self.hit(point);
        self.pressed = hit;
        hit.is_some()
    }

    pub(super) fn release(&mut self, point: Option<[i32; 2]>) -> Option<CoopOverlayAction> {
        let pressed = self.pressed.take()?;
        let hit = point.and_then(|p| self.hit(p));
        (hit == Some(pressed)).then_some(pressed)
    }

    pub(super) fn layout_and_draw(
        &mut self,
        frame: &mut sims_ui::frame::Frame,
        art: &Art,
        panel: sims_ui::frame::Rect,
        hosting: bool,
        pointer: Option<[i32; 2]>,
    ) {
        let bar_y = panel.y + panel.height + 4;
        let btn_h = 20;
        let gap = 4;
        let fh = i32::try_from(frame.height()).unwrap_or(600);
        if bar_y + btn_h >= fh - 4 {
            self.clear_rects();
            return;
        }
        if hosting {
            let btn_w = ((panel.width - gap * 2) / 3).max(40);
            self.lobby_rect = Some(sims_ui::frame::Rect::new(panel.x, bar_y, btn_w, btn_h));
            self.copy_rect = Some(sims_ui::frame::Rect::new(
                panel.x + btn_w + gap,
                bar_y,
                btn_w,
                btn_h,
            ));
            let leave_x = panel.x + (btn_w + gap) * 2;
            let leave_w = (panel.x + panel.width - leave_x).max(40);
            self.leave_rect = Some(sims_ui::frame::Rect::new(leave_x, bar_y, leave_w, btn_h));
        } else {
            let btn_w = ((panel.width - gap) / 2).max(48);
            self.lobby_rect = Some(sims_ui::frame::Rect::new(panel.x, bar_y, btn_w, btn_h));
            self.copy_rect = None;
            let leave_x = panel.x + btn_w + gap;
            let leave_w = (panel.x + panel.width - leave_x).max(48);
            self.leave_rect = Some(sims_ui::frame::Rect::new(leave_x, bar_y, leave_w, btn_h));
        }

        let draw_btn = |frame: &mut sims_ui::frame::Frame,
                        rect: sims_ui::frame::Rect,
                        label: &str,
                        action: CoopOverlayAction,
                        danger: bool| {
            let hovered = pointer.is_some_and(|[px, py]| rect.contains(px, py));
            let active = self.pressed == Some(action) && hovered;
            let (bg, border, fg) = if danger {
                if active {
                    ([138, 36, 48], [255, 160, 160], [255, 255, 255])
                } else if hovered {
                    ([110, 30, 42], [230, 120, 130], [255, 232, 232])
                } else {
                    ([74, 22, 34], [176, 86, 98], [235, 200, 205])
                }
            } else if active {
                ([30, 88, 176], [0, 255, 255], [0, 255, 255])
            } else if hovered {
                ([26, 62, 146], [136, 178, 232], [255, 255, 255])
            } else {
                ([16, 36, 108], [88, 120, 204], [195, 205, 205])
            };
            frame.fill(rect, bg);
            frame.fill(
                sims_ui::frame::Rect::new(rect.x, rect.y, rect.width, 1),
                border,
            );
            frame.fill(
                sims_ui::frame::Rect::new(rect.x, rect.y + rect.height - 1, rect.width, 1),
                border,
            );
            frame.fill(
                sims_ui::frame::Rect::new(rect.x, rect.y, 1, rect.height),
                border,
            );
            frame.fill(
                sims_ui::frame::Rect::new(rect.x + rect.width - 1, rect.y, 1, rect.height),
                border,
            );
            if let Some(font) = art.font(10).or_else(|| art.font(12)) {
                let tw = font.width(label);
                let tx = rect.x + (rect.width - tw) / 2;
                let ty = rect.y + (rect.height - font.line_height) / 2;
                font.draw(frame, label, [tx, ty], fg);
            }
        };

        if let Some(r) = self.lobby_rect {
            draw_btn(frame, r, "Lobby", CoopOverlayAction::OpenLobby, false);
        }
        if let Some(r) = self.copy_rect {
            let label = if self.copied_flash { "Copied" } else { "Copy" };
            draw_btn(frame, r, label, CoopOverlayAction::CopyTicket, false);
        }
        if let Some(r) = self.leave_rect {
            draw_btn(frame, r, "Leave", CoopOverlayAction::Leave, true);
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct CoopBuyPreview {
    pub(super) guid: u32,
    pub(super) existing_object_id: Option<u16>,
    pub(super) position: [i32; 3],
    pub(super) facing: i16,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_coop_plumbob_diamond(
    canvas: &mut Canvas,
    cx: i32,
    cy: i32,
    half_w: i32,
    half_h: i32,
    color: [u8; 3],
    bright_ring: bool,
    viewport: (i32, i32),
) {
    if half_w <= 0 || half_h <= 0 {
        return;
    }
    let width = canvas.width as i32;
    let light = [
        color[0].saturating_add(55),
        color[1].saturating_add(55),
        color[2].saturating_add(55),
    ];
    let shadow = [
        (u16::from(color[0]) * 3 / 5) as u8,
        (u16::from(color[1]) * 3 / 5) as u8,
        (u16::from(color[2]) * 3 / 5) as u8,
    ];
    let outline = if bright_ring {
        [255, 255, 255]
    } else {
        [14, 22, 34]
    };

    for dy in -half_h..=half_h {
        let py = cy + dy;
        if py < 0 || py >= viewport.1 {
            continue;
        }
        let span = ((half_h - dy.abs()) * half_w) / half_h;
        let row = py as usize * width as usize;
        for dx in -span..=span {
            let px = cx + dx;
            if px < 0 || px >= viewport.0 {
                continue;
            }
            let is_edge = dx == -span || dx == span || dy.abs() == half_h;
            let rgb = if is_edge {
                outline
            } else if dx < 0 && dy < 0 {
                light
            } else if dx > 0 && dy > 0 {
                shadow
            } else {
                color
            };
            canvas.color[row + px as usize] = sims_render::pack_rgb(rgb);
        }
    }
}

/// Adds `items` to the requests the host has yet to take, keeping at
/// most `kept`: the oldest go first.
pub(super) fn keep<T>(queue: &mut VecDeque<T>, items: Vec<T>, kept: usize) {
    queue.extend(items);
    let over = queue.len().saturating_sub(kept);
    queue.drain(..over);
}
