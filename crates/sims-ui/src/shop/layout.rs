//! [`ShopPickerDialog`]'s list and choice-dialog geometry.

use super::{
    CARD_HEIGHT, CHOICE_VIEW, ChoiceDialog, ChoiceMetrics, SCROLL_BTN_WIDTH, ShopLayout,
    ShopPickerDialog, ShopSnapshot,
};
use crate::frame::Rect;

impl ShopPickerDialog {
    /// Computes responsive dialog geometry centered inside `frame_size`.
    /// A choice dialog ([`ShopSnapshot::choice`]) takes the native
    /// geometry, sized by [`ShopPickerDialog::choice_metrics`]: the
    /// measures taken since it opened ([`ShopPickerDialog::measure_choice`]
    /// or its first draw), or, while a press is held, those the press was
    /// hit with.
    pub fn layout(&self, frame_size: [u32; 2], snapshot: &ShopSnapshot) -> ShopLayout {
        self.layout_with(frame_size, snapshot, self.pressed_metrics)
    }

    /// The size of `choice`'s 3D view laid out with `metrics`, which
    /// does not depend on the screen: [`CHOICE_VIEW`] for the clothing
    /// and charm dialogs (0x509779), and for the pet's the room between
    /// its arrows (0x521e41..0x521f7d), the window's width less 2 by (9 +
    /// 18) wide and 300 less the title's line, 18, a button (33) and 36
    /// high: 246 by 193 for a 300-wide window and a 20-pixel line. The
    /// view's own `SetRect` (0x5e4a34, through 0x4cb040) keeps the size
    /// it is given, so the centring that follows (0x521f8f..0x521fc5)
    /// leaves it where the area starts. It is what
    /// [`ShopPickerDialog::layout`]'s `preview_pane` is for those
    /// measures, worked out without a screen and saturating, so measures
    /// of any size give a size (none below 0).
    pub fn choice_view_size(choice: ChoiceDialog, metrics: ChoiceMetrics) -> [u32; 2] {
        if choice != ChoiceDialog::Pet {
            return CHOICE_VIEW;
        }
        let [title_w, title_h] = metrics.title;
        let needed = title_w.max(
            metrics
                .ok_width
                .saturating_add(metrics.cancel_width)
                .saturating_add(15),
        );
        let width = if needed > 300 {
            needed.saturating_add(10)
        } else {
            300
        };
        // 9 and an arrow (18) in from each side; from the title's line
        // plus 18 down to a button (33) and 36 above the bottom.
        let view_w = width.saturating_sub(2 * (9 + 18));
        let view_h = (300i32 - 33 - 2 * 18 - 18).saturating_sub(title_h);
        [view_w, view_h].map(|v| u32::try_from(v).unwrap_or(0))
    }

    /// [`ShopPickerDialog::layout`], a choice dialog sized by `metrics`
    /// when given.
    pub(super) fn layout_with(
        &self,
        frame_size: [u32; 2],
        snapshot: &ShopSnapshot,
        metrics: Option<ChoiceMetrics>,
    ) -> ShopLayout {
        let fw = i32::try_from(frame_size[0]).unwrap_or(800).max(1);
        let fh = i32::try_from(frame_size[1]).unwrap_or(600).max(1);
        if let Some(choice) = snapshot.choice {
            let metrics = metrics.unwrap_or_else(|| self.choice_metrics(choice));
            return Self::choice_layout(fw, fh, choice, metrics);
        }

        let margin = 12;
        let max_w = (fw - margin * 2).max(220).min(fw);
        let max_h = (fh - margin * 2).max(200).min(fh);
        let wants_preview = snapshot.preview_image.is_some() || snapshot.tried_on_item_id.is_some();
        let show_preview = wants_preview && max_w >= 380;
        let width = if show_preview {
            680.min(max_w)
        } else {
            540.min(max_w)
        };
        let height = 420.min(max_h);
        let x = ((fw - width) / 2).max(0);
        let y = ((fh - height) / 2).max(0);
        let dialog = Rect::new(x, y, width, height);

        let pad = 16;
        let inner_x = dialog.x + pad;
        let inner_w = (dialog.width - pad * 2).max(120);

        let title_bar = Rect::new(inner_x, dialog.y + 12, inner_w, 20);
        let wallet_bar = if snapshot.hide_wallet_and_prices {
            Rect::new(inner_x, title_bar.y + title_bar.height, inner_w, 0)
        } else {
            Rect::new(inner_x, title_bar.y + title_bar.height + 2, inner_w, 18)
        };

        let footer_h = 30;
        let footer_y = dialog.y + dialog.height - footer_h - 14;
        let gap = 8;
        let hide_try_on =
            snapshot.hide_wallet_and_prices && !snapshot.items.iter().any(|i| i.supports_try_on);
        let (try_on_btn, buy_btn, cancel_btn) = if hide_try_on {
            let btn_w = ((inner_w - gap) / 2).max(48);
            let buy_btn = Rect::new(inner_x, footer_y, btn_w, footer_h);
            let cancel_x = inner_x + btn_w + gap;
            let cancel_btn = Rect::new(
                cancel_x,
                footer_y,
                (inner_x + inner_w - cancel_x).max(48),
                footer_h,
            );
            (Rect::new(inner_x, footer_y, 0, 0), buy_btn, cancel_btn)
        } else {
            let btn_w = ((inner_w - gap * 2) / 3).max(48);
            let try_on_btn = Rect::new(inner_x, footer_y, btn_w, footer_h);
            let buy_btn = Rect::new(inner_x + btn_w + gap, footer_y, btn_w, footer_h);
            let cancel_x = inner_x + (btn_w + gap) * 2;
            let cancel_btn = Rect::new(
                cancel_x,
                footer_y,
                (inner_x + inner_w - cancel_x).max(48),
                footer_h,
            );
            (try_on_btn, buy_btn, cancel_btn)
        };

        let detail_h = if dialog.height < 260 { 22 } else { 32 };
        let detail_bar = Rect::new(inner_x, footer_y - detail_h - 8, inner_w, detail_h);

        let list_y = wallet_bar.y + wallet_bar.height + 6;
        let list_h = (detail_bar.y - list_y - 6).max(CARD_HEIGHT);
        let (list_area, preview_pane, rotate_left_btn, rotate_right_btn) = if show_preview {
            let preview_w = 136.min((inner_w / 3).max(96));
            let list_w = (inner_w - preview_w - gap).max(160);
            let list_area = Rect::new(inner_x, list_y, list_w, list_h);
            let pane = Rect::new(
                inner_x + list_w + gap,
                list_y,
                (inner_w - list_w - gap).max(72),
                list_h,
            );
            let rot_h = 22.min((pane.height / 4).max(16));
            let rot_y = pane.y + pane.height - rot_h - 4;
            let rot_w = ((pane.width - 12) / 2).max(20);
            let left = Rect::new(pane.x + 4, rot_y, rot_w, rot_h);
            let right = Rect::new(pane.x + pane.width - rot_w - 4, rot_y, rot_w, rot_h);
            (list_area, Some(pane), Some(left), Some(right))
        } else {
            (
                Rect::new(inner_x, list_y, inner_w, list_h),
                None,
                None,
                None,
            )
        };

        let capacity = (list_area.height / CARD_HEIGHT).max(1) as usize;
        let needs_scroll = snapshot.items.len() > capacity;
        let scroll = self.effective_scroll(snapshot, capacity);

        let card_w = if needs_scroll {
            (list_area.width - SCROLL_BTN_WIDTH - 4).max(60)
        } else {
            (list_area.width - 4).max(60)
        };

        let mut visible_cards = Vec::new();
        for vis in 0..capacity {
            let idx = scroll + vis;
            if idx >= snapshot.items.len() {
                break;
            }
            let cy = list_area.y + 2 + vis as i32 * CARD_HEIGHT;
            let ch = (CARD_HEIGHT - 2).min(list_area.y + list_area.height - 2 - cy);
            if ch > 0 {
                visible_cards.push((idx, Rect::new(list_area.x + 2, cy, card_w, ch)));
            }
        }

        let (scroll_up, scroll_down) = if needs_scroll {
            let sx = list_area.x + list_area.width - SCROLL_BTN_WIDTH - 1;
            let sh = (list_area.height / 2 - 3).clamp(16, 26);
            (
                Some(Rect::new(sx, list_area.y + 2, SCROLL_BTN_WIDTH, sh)),
                Some(Rect::new(
                    sx,
                    list_area.y + list_area.height - sh - 2,
                    SCROLL_BTN_WIDTH,
                    sh,
                )),
            )
        } else {
            (None, None)
        };

        ShopLayout {
            dialog,
            title_bar,
            wallet_bar,
            list_area,
            visible_cards,
            scroll_up,
            scroll_down,
            preview_pane,
            rotate_left_btn,
            rotate_right_btn,
            previous_btn: None,
            next_btn: None,
            detail_bar,
            try_on_btn,
            buy_btn,
            cancel_btn,
        }
    }

    /// The native choice dialogs' geometry, in a window 300 by 400 for
    /// the clothing and charm dialogs (the Dialog primitive's windows,
    /// 0x4417c6..0x441908 and 0x4419b9..0x441aed) and 300 by 300 for the
    /// pet's (0x441c0f..0x441d29), centred on the screen with halves
    /// truncated (0x44189a..0x4418b1). The layout reads the frame's border
    /// (+0x130), which is set only after it (0x509818, 0x537302), so every
    /// margin counts from the window's own edges, and the frame
    /// (`PopupInfoTiles`, 0x53745d) covers the whole window:
    ///
    /// - a window narrower than the title's box or than the two buttons
    ///   and 15 is widened to the wider of them plus 10 and centred again
    ///   (0x509320..0x5093dc, the charm's 0x536e5d..0x536ea0, the pet's
    ///   0x521b2a..0x521be6);
    /// - the title's box ([`ChoiceMetrics::title`]) centred across the
    ///   window, 9 from its top (0x5093e9..0x509438), its text centred in
    ///   it;
    /// - OK and Cancel ([`ChoiceMetrics`]) 9 above its bottom, splitting
    ///   the width left over into three equal gaps: OK one gap in, Cancel
    ///   one gap after OK (0x509454..0x509502), a `WinBtn` cell (33) high;
    /// - clothing and charm: the area between 9 in from each side, from
    ///   the title's height plus 18 to 18 above the buttons
    ///   (0x509507..0x5095a0), with the 200 by 300 3D view centred in it
    ///   and an 18 by 34 arrow 9 pixels outside each side of the view,
    ///   centred on the area's height (0x5096d1..0x5097c4);
    /// - pet: the arrows 9 in from each side and the view filling the area
    ///   between them, from the title's height plus 18 to 36 above the
    ///   buttons, the arrows centred on its height (0x521e41..0x521f7d).
    ///   Its view is not [`CHOICE_VIEW`]: 246 by 193 for the 300-wide
    ///   window and a 20-pixel title line.
    fn choice_layout(fw: i32, fh: i32, choice: ChoiceDialog, metrics: ChoiceMetrics) -> ShopLayout {
        let (arrow_w, arrow_h) = (18, 34);
        let inset = 9;
        let pet = choice == ChoiceDialog::Pet;
        let height = if pet { 300 } else { 400 };
        let [title_w, title_h] = metrics.title;
        let (ok_w, cancel_w, btn_h) = (metrics.ok_width, metrics.cancel_width, 33);
        let needed = title_w.max(ok_w.saturating_add(cancel_w).saturating_add(15));
        let width = if needed > 300 {
            needed.saturating_add(10)
        } else {
            300
        };
        let dialog = Rect::new(
            ((fw - width) / 2).max(0),
            ((fh - height) / 2).max(0),
            width,
            height,
        );
        let title_bar = Rect::new(
            dialog.x + (width - title_w) / 2,
            dialog.y + inset,
            title_w,
            title_h,
        );
        let footer_y = dialog.y + height - btn_h - inset;
        let gap = (width - ok_w - cancel_w) / 3;
        let buy_btn = Rect::new(dialog.x + gap, footer_y, ok_w, btn_h);
        let cancel_btn = Rect::new(dialog.x + ok_w + 2 * gap, footer_y, cancel_w, btn_h);
        let top = dialog.y + title_h + 18;
        let (view, previous_btn, next_btn) = if pet {
            let (left, right) = (
                dialog.x + inset + arrow_w,
                dialog.x + width - inset - arrow_w,
            );
            let bottom = dialog.y + height - btn_h - 2 * 18;
            let arrow_y = top + (bottom - top - arrow_h) / 2;
            (
                Rect::new(left, top, right - left, bottom - top),
                Rect::new(dialog.x + inset, arrow_y, arrow_w, arrow_h),
                Rect::new(right, arrow_y, arrow_w, arrow_h),
            )
        } else {
            let [view_w, view_h] = CHOICE_VIEW.map(|v| v as i32);
            let (left, right) = (dialog.x + inset, dialog.x + width - inset);
            let bottom = dialog.y + height - btn_h - 18;
            let side = (right - left - view_w) / 2;
            let arrow_y = top + (bottom - top - arrow_h) / 2;
            (
                Rect::new(
                    left + side,
                    top + (bottom - top - view_h) / 2,
                    view_w,
                    view_h,
                ),
                Rect::new(left + side - arrow_w - inset, arrow_y, arrow_w, arrow_h),
                Rect::new(right - side + inset, arrow_y, arrow_w, arrow_h),
            )
        };
        let none = Rect::new(dialog.x + inset, footer_y, 0, 0);
        ShopLayout {
            dialog,
            title_bar,
            wallet_bar: none,
            list_area: none,
            visible_cards: Vec::new(),
            scroll_up: None,
            scroll_down: None,
            preview_pane: Some(view),
            rotate_left_btn: None,
            rotate_right_btn: None,
            previous_btn: Some(previous_btn),
            next_btn: Some(next_btn),
            detail_bar: none,
            try_on_btn: none,
            buy_btn,
            cancel_btn,
        }
    }
}
