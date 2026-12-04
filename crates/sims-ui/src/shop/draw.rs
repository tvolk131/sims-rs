//! [`ShopPickerDialog`]'s list picker and choice dialog painting.

use super::paint::{
    ButtonState, draw_aspect_fit, draw_button, draw_button_in, draw_clipped_text, draw_detail_bar,
    draw_dialog_frame, draw_outline, draw_wrapped_text,
};
use super::{
    BUTTON_FONT, CARD_BG, CARD_HEIGHT, CARD_HOVER_BG, CARD_SELECTED_BG, CLOTHING_NEXT,
    CLOTHING_PREVIOUS, ChoiceDialog, ChoiceMetrics, CurrencyKind, DETAIL_BG, ICON_SLOT_BG, LIST_BG,
    LIST_BORDER, ShopHit, ShopKind, ShopLayout, ShopPickerDialog, ShopSnapshot, ShopStrings,
    TEXT_DISABLED, TEXT_ERROR, TEXT_HOVER, TEXT_MAGIC, TEXT_NORMAL, TEXT_OK, TEXT_SELECTED,
    TEXT_WARNING, TITLE_FONT,
};
use crate::art::Art;
use crate::frame::{Frame, Rect};

impl ShopPickerDialog {
    fn button_state(&self, target: ShopHit, enabled: bool) -> ButtonState {
        if !enabled {
            ButtonState::Disabled
        } else if self.pressed == Some(target) && self.hovered == Some(target) {
            ButtonState::Selected
        } else if self.hovered == Some(target) {
            ButtonState::Hover
        } else {
            ButtonState::Normal
        }
    }

    /// The item card under the pointer in `layout`, measured at the
    /// pointer's last point rather than kept from the last pointer event:
    /// a keyboard selection the list follows (or any other scroll) moves
    /// the cards under a still pointer, and the card it lands on is the
    /// one that lights up.
    fn card_hover(&self, layout: &ShopLayout) -> Option<usize> {
        match self.pointer.and_then(|[x, y]| layout.hit(x, y)) {
            Some(ShopHit::ItemCard(idx)) => Some(idx),
            _ => None,
        }
    }

    /// What the draw lights in `layout`: the card under the kept pointer,
    /// and any other control by the stored hover.
    pub(super) fn drawn_hover(&self, layout: &ShopLayout) -> (Option<usize>, Option<ShopHit>) {
        if !self.open {
            return (None, None);
        }
        let other = self
            .hovered
            .filter(|hit| !matches!(hit, ShopHit::ItemCard(_)));
        (self.card_hover(layout), other)
    }

    /// Draws the shop / wardrobe / pet adoption / Magic Town vendor picker.
    pub fn draw(
        &self,
        frame: &mut Frame,
        snapshot: &ShopSnapshot,
        strings: &ShopStrings,
        art: &Art,
    ) {
        if !self.open {
            return;
        }
        if let Some(choice) = snapshot.choice {
            // Measured once, as native makes the dialog.
            let _ = self
                .choice_metrics
                .get_or_init(|| (choice, ChoiceMetrics::measure(choice, strings, art)));
        }
        let layout = self.layout([frame.width(), frame.height()], snapshot);
        draw_dialog_frame(frame, art, layout.dialog);
        if let Some(choice) = snapshot.choice {
            self.draw_choice(frame, snapshot, strings, art, &layout, choice);
            return;
        }

        let title_font = art.font(12).or_else(|| art.font(10));
        let body_font = art.font(10).or_else(|| art.font(12));
        let small_font = art.font(9).or_else(|| art.font(10));
        let card_hover = self.card_hover(&layout);

        // Header title.
        if let Some(font) = title_font {
            let base_title = snapshot
                .title_override
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| strings.title_for(snapshot.kind));
            let title = match snapshot
                .shopper_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(name) => format!("{base_title} — {name}"),
                None => base_title.to_owned(),
            };
            draw_clipped_text(
                frame,
                font,
                &title,
                [layout.title_bar.x, layout.title_bar.y + 1],
                layout.title_bar.width,
                TEXT_HOVER,
            );
        }

        // Wallet balance bar (Simoleons & MagiCoins).
        if !snapshot.hide_wallet_and_prices
            && layout.wallet_bar.height > 0
            && let Some(font) = small_font
        {
            let sim_str = format!(
                "Funds: {}",
                CurrencyKind::Simoleons.format_price(snapshot.wallet.simoleons)
            );
            let mc_str = format!(
                "MagiCoins: {}",
                CurrencyKind::MagiCoins.format_price(snapshot.wallet.magic_coins)
            );
            let show_magic = snapshot.kind == ShopKind::MagicVendor
                || snapshot.wallet.magic_coins > 0
                || snapshot
                    .items
                    .iter()
                    .any(|i| i.currency == CurrencyKind::MagiCoins);
            let wallet_text = if show_magic {
                format!("{sim_str}   |   {mc_str}")
            } else {
                sim_str
            };
            draw_clipped_text(
                frame,
                font,
                &wallet_text,
                [layout.wallet_bar.x, layout.wallet_bar.y + 2],
                layout.wallet_bar.width,
                if snapshot.kind == ShopKind::MagicVendor {
                    TEXT_MAGIC
                } else {
                    TEXT_OK
                },
            );
        }

        // Scrollable item card list.
        frame.fill(layout.list_area, LIST_BG);
        draw_outline(frame, layout.list_area, LIST_BORDER);

        let selected_idx = self.selected_index(snapshot);
        if snapshot.items.is_empty() {
            if let Some(font) = body_font {
                draw_clipped_text(
                    frame,
                    font,
                    "No items available.",
                    [layout.list_area.x + 10, layout.list_area.y + 10],
                    (layout.list_area.width - 20).max(20),
                    TEXT_NORMAL,
                );
            }
        } else {
            for &(idx, card_rect) in &layout.visible_cards {
                let Some(item) = snapshot.items.get(idx) else {
                    continue;
                };
                let is_selected = selected_idx == Some(idx);
                let is_hovered = card_hover == Some(idx);
                let is_tried = snapshot
                    .tried_on_item_id
                    .as_deref()
                    .is_some_and(|id| id == item.id);
                let affordable = snapshot.wallet.can_afford(item.price, item.currency);

                let bg = if is_selected {
                    CARD_SELECTED_BG
                } else if is_hovered {
                    CARD_HOVER_BG
                } else {
                    CARD_BG
                };
                frame.fill(card_rect, bg);
                draw_outline(
                    frame,
                    card_rect,
                    if is_selected {
                        TEXT_SELECTED
                    } else {
                        LIST_BORDER
                    },
                );

                // Icon / portrait slot (42x42 centered vertically).
                let icon_size = (card_rect.height - 10).clamp(24, 42);
                let icon_rect = Rect::new(
                    card_rect.x + 6,
                    card_rect.y + (card_rect.height - icon_size) / 2,
                    icon_size,
                    icon_size,
                );
                frame.fill(icon_rect, ICON_SLOT_BG);
                draw_outline(frame, icon_rect, LIST_BORDER);
                if let Some(icon) = item.icon.as_ref() {
                    draw_aspect_fit(
                        frame,
                        icon,
                        Rect::new(
                            icon_rect.x + 1,
                            icon_rect.y + 1,
                            (icon_rect.width - 2).max(1),
                            (icon_rect.height - 2).max(1),
                        ),
                    );
                }

                // Price label on top-right (hidden for non-monetary pickers).
                let text_x = icon_rect.x + icon_rect.width + 8;
                let desc_w = (card_rect.x + card_rect.width - text_x - 8).max(20);
                let name_w = if snapshot.hide_wallet_and_prices {
                    desc_w
                } else {
                    let price_str = item.currency.format_price(item.price);
                    let price_w = body_font.map_or(56, |f| f.width(&price_str).max(40)) + 8;
                    let price_x = (card_rect.x + card_rect.width - price_w - 4)
                        .max(icon_rect.x + icon_rect.width + 8);
                    let price_color = if !item.available || item.price < 0 {
                        TEXT_DISABLED
                    } else if item.owned {
                        TEXT_NORMAL
                    } else if !affordable {
                        TEXT_ERROR
                    } else if item.currency == CurrencyKind::MagiCoins {
                        TEXT_MAGIC
                    } else {
                        TEXT_OK
                    };
                    if let Some(font) = body_font {
                        draw_clipped_text(
                            frame,
                            font,
                            &price_str,
                            [price_x, card_rect.y + 5],
                            (card_rect.x + card_rect.width - price_x - 4).max(16),
                            price_color,
                        );
                    }
                    (price_x - text_x - 6).max(20)
                };
                if let Some(font) = body_font {
                    let mut name_text = item.name.clone();
                    if is_tried {
                        name_text.push_str(" [Preview]");
                    } else if item.owned {
                        name_text.push_str(" [Owned]");
                    }
                    draw_clipped_text(
                        frame,
                        font,
                        &name_text,
                        [text_x, card_rect.y + 5],
                        name_w,
                        if is_selected {
                            TEXT_SELECTED
                        } else if item.available {
                            TEXT_HOVER
                        } else {
                            TEXT_DISABLED
                        },
                    );
                }
                if let Some(font) = small_font {
                    let desc_rect = Rect::new(
                        text_x,
                        card_rect.y + 21,
                        desc_w,
                        (card_rect.height - 25).max(12),
                    );
                    draw_wrapped_text(frame, font, &item.description, desc_rect, TEXT_NORMAL);
                }
            }
        }

        // Scroll buttons.
        let capacity = (layout.list_area.height / CARD_HEIGHT).max(1) as usize;
        let max_scroll = snapshot.items.len().saturating_sub(capacity);
        let eff_scroll = self.effective_scroll(snapshot, capacity);
        if let Some(up) = layout.scroll_up {
            draw_button(
                frame,
                art,
                up,
                "^",
                self.button_state(ShopHit::ScrollUp, eff_scroll > 0),
            );
        }
        if let Some(down) = layout.scroll_down {
            draw_button(
                frame,
                art,
                down,
                "v",
                self.button_state(ShopHit::ScrollDown, eff_scroll < max_scroll),
            );
        }

        // Optional right-hand 3D Sim Try-On preview pane.
        if let Some(pane) = layout.preview_pane {
            frame.fill(pane, DETAIL_BG);
            draw_outline(frame, pane, LIST_BORDER);

            let rot_top = layout
                .rotate_left_btn
                .map_or(pane.y + pane.height - 4, |r| r.y - 4);
            let label_h = if snapshot.preview_label.is_some() {
                small_font.map_or(14, |f| f.line_height + 4)
            } else {
                0
            };
            let img_bounds = Rect::new(
                pane.x + 4,
                pane.y + 4,
                (pane.width - 8).max(1),
                (rot_top - (pane.y + 4) - label_h).max(16),
            );
            frame.fill(img_bounds, ICON_SLOT_BG);
            draw_outline(frame, img_bounds, LIST_BORDER);

            if let Some(img) = snapshot.preview_image.as_ref() {
                draw_aspect_fit(
                    frame,
                    img,
                    Rect::new(
                        img_bounds.x + 2,
                        img_bounds.y + 2,
                        (img_bounds.width - 4).max(1),
                        (img_bounds.height - 4).max(1),
                    ),
                );
            } else if let Some(font) = small_font {
                let fallback = snapshot
                    .preview_label
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Preview N/A");
                let text_rect = Rect::new(
                    img_bounds.x + 6,
                    img_bounds.y + (img_bounds.height / 2 - font.line_height).max(4),
                    (img_bounds.width - 12).max(16),
                    (img_bounds.height - 8).max(12),
                );
                draw_wrapped_text(frame, font, fallback, text_rect, TEXT_WARNING);
            }

            if let Some(label) = snapshot
                .preview_label
                .as_deref()
                .filter(|s| !s.trim().is_empty() && snapshot.preview_image.is_some())
                && let Some(font) = small_font
                && label_h > 0
            {
                draw_clipped_text(
                    frame,
                    font,
                    label,
                    [pane.x + 6, img_bounds.y + img_bounds.height + 2],
                    (pane.width - 12).max(16),
                    TEXT_SELECTED,
                );
            }

            let can_rotate = snapshot.preview_image.is_some();
            if let Some(left) = layout.rotate_left_btn {
                draw_button(
                    frame,
                    art,
                    left,
                    "<",
                    self.button_state(ShopHit::RotateLeft, can_rotate),
                );
            }
            if let Some(right) = layout.rotate_right_btn {
                draw_button(
                    frame,
                    art,
                    right,
                    ">",
                    self.button_state(ShopHit::RotateRight, can_rotate),
                );
            }
        }

        // Detail / affordability status bar.
        draw_detail_bar(frame, art, layout.detail_bar);
        if let Some(font) = small_font {
            let (msg, color) = if let Some(hint) = self.selected_status_hint(snapshot) {
                (hint.to_owned(), TEXT_WARNING)
            } else if let Some(item) = self.selected_item(snapshot) {
                if snapshot.hide_wallet_and_prices {
                    (format!("Selected: {}", item.name), TEXT_NORMAL)
                } else {
                    (
                        format!(
                            "Selected: {} ({})",
                            item.name,
                            item.currency.format_price(item.price)
                        ),
                        TEXT_NORMAL,
                    )
                }
            } else {
                ("Select an item.".to_owned(), TEXT_NORMAL)
            };
            let ty =
                layout.detail_bar.y + ((layout.detail_bar.height - font.line_height) / 2).max(2);
            draw_clipped_text(
                frame,
                font,
                &msg,
                [layout.detail_bar.x + 8, ty],
                (layout.detail_bar.width - 16).max(20),
                color,
            );
        }

        // Footer buttons: Try On (when shown), Buy/Confirm, Cancel.
        if layout.try_on_btn.width > 0 && layout.try_on_btn.height > 0 {
            draw_button(
                frame,
                art,
                layout.try_on_btn,
                &strings.try_on,
                self.button_state(ShopHit::TryOnButton, self.can_try_on_selected(snapshot)),
            );
        }
        let buy_label = snapshot
            .buy_label_override
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| strings.buy_label_for(snapshot.kind));
        draw_button(
            frame,
            art,
            layout.buy_btn,
            buy_label,
            self.button_state(ShopHit::BuyButton, self.can_buy_selected(snapshot)),
        );
        draw_button(
            frame,
            art,
            layout.cancel_btn,
            &strings.cancel,
            self.button_state(ShopHit::CancelButton, true),
        );
    }
}

impl ShopPickerDialog {
    /// The native choice dialog: title, 3D view, arrows, OK and Cancel.
    fn draw_choice(
        &self,
        frame: &mut Frame,
        snapshot: &ShopSnapshot,
        strings: &ShopStrings,
        art: &Art,
        layout: &ShopLayout,
        choice: ChoiceDialog,
    ) {
        if let Some(font) = [TITLE_FONT, 12, 10]
            .into_iter()
            .find_map(|size| art.font(size))
        {
            // Centred in its box (`+0x1c(2)`, 0x509298), whose width is
            // the text's plus 5, as tall as the line; the label draws in
            // the box less 2 on every side (0x5e9b56..0x5e9b5c,
            // 0x5ea024..0x5ea03d), from its top (0x60b4a1 does not centre
            // lines), so the text starts 2 down.
            let title = strings.choice_title(choice);
            let bar = layout.title_bar;
            let width = font.width(title).min(bar.width);
            draw_clipped_text(
                frame,
                font,
                title,
                [bar.x + (bar.width - width) / 2, bar.y + 2],
                bar.width,
                TEXT_HOVER,
            );
        }
        match (layout.preview_pane, snapshot.preview_image.as_ref()) {
            (Some(view), Some(image)) => {
                // Native stands the model at the view's middle, 20 above
                // its bottom (0x56cf7a..0x56cfa4), so a picture rendered at
                // another size (the host's, not the view's) is centred
                // across the view and its bottom kept on the view's
                // bottom, cut to the view where it is larger.
                let (w, h) = (image.width as i32, image.height as i32);
                let cut_x = ((w - view.width) / 2).max(0);
                let cut_y = (h - view.height).max(0);
                let source = Rect::new(cut_x, cut_y, w.min(view.width), h.min(view.height));
                let x = view.x + ((view.width - w) / 2).max(0);
                let y = view.y + (view.height - h).max(0);
                frame.draw(image, source, [x, y]);
            }
            (Some(view), None) => {
                // Not native: when the 3D view cannot render (a missing
                // skeleton or mesh), name the candidate so OK never accepts
                // an unseen choice.
                if let Some(font) = art.font(10).or_else(|| art.font(12)) {
                    let name = self.chosen_item(snapshot).map(|item| item.name.as_str());
                    let note = snapshot
                        .preview_label
                        .as_deref()
                        .filter(|label| Some(*label) != name);
                    let line_h = 14;
                    let mut y = view.y + view.height / 2 - line_h;
                    for line in name.into_iter().chain(note) {
                        let width = font.width(line).min(view.width);
                        draw_clipped_text(
                            frame,
                            font,
                            line,
                            [view.x + (view.width - width) / 2, y],
                            view.width,
                            TEXT_HOVER,
                        );
                        y += line_h;
                    }
                }
            }
            _ => {}
        }
        // Native arrows wrap, so both stay live while there is a choice.
        let movable = snapshot.items.len() > 1;
        for (rect, hit, id, enabled) in [
            (
                layout.previous_btn,
                ShopHit::PreviousItem,
                CLOTHING_PREVIOUS,
                movable,
            ),
            (layout.next_btn, ShopHit::NextItem, CLOTHING_NEXT, movable),
        ] {
            let Some(rect) = rect else {
                continue;
            };
            let state = self.button_state(hit, enabled);
            if let Some(cell) = art.cell(id, 4, state.cell()) {
                frame.draw_all(&cell, [rect.x, rect.y]);
            } else {
                draw_button(frame, art, rect, "", state);
            }
        }
        // A standard button paints its label in the font it measured it
        // with, the 12-point one (`SetText`, 0x5f7927, sets slot 12 at
        // 0x5f794b; the paint reads it at 0x5f78d4).
        draw_button_in(
            frame,
            art,
            layout.buy_btn,
            &strings.ok,
            self.button_state(ShopHit::BuyButton, self.can_buy_selected(snapshot)),
            [BUTTON_FONT, 10],
        );
        draw_button_in(
            frame,
            art,
            layout.cancel_btn,
            strings.choice_cancel(choice),
            self.button_state(ShopHit::CancelButton, true),
            [BUTTON_FONT, 10],
        );
    }
}
