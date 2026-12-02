//! Drawing the Buy Mode panel.

use super::*;

/// Draws the Buy Mode strip widgets, active sell prompt, and selected item
/// popup card into `frame`.
pub fn draw(
    frame: &mut Frame,
    art: &Art,
    thumbnails: &Thumbnails,
    layout: &BuyLayout,
    pointer: Option<[i32; 2]>,
) {
    draw_with_slide(frame, art, thumbnails, layout, pointer, 0);
}

/// Like [`draw`], passing a vertical `slide_offset_y` (`0..=STRIP`) for
/// `cWinDisposePopup`'s slide-up animation (`0x50cf8b..0x50d031`).
pub fn draw_with_slide(
    frame: &mut Frame,
    art: &Art,
    thumbnails: &Thumbnails,
    layout: &BuyLayout,
    pointer: Option<[i32; 2]>,
    slide_offset_y: i32,
) {
    if let Some(prompt) = &layout.sell_prompt {
        draw_dispose_popup(frame, art, thumbnails, prompt, slide_offset_y);
        return;
    }

    for widget in &layout.widgets {
        let hovered = pointer.is_some_and(|[px, py]| widget.rect.contains(px, py));
        match widget.kind {
            BuyWidgetKind::Button {
                id,
                selected,
                enabled,
            } => {
                let cell = if !enabled {
                    3
                } else if selected {
                    1
                } else if hovered {
                    2
                } else {
                    0
                };
                if let Some(img) = art.cell(id, 4, cell) {
                    frame.draw_all(&img, [widget.rect.x, widget.rect.y]);
                }
            }
            BuyWidgetKind::Slot {
                guid,
                selected,
                affordable,
            } => {
                let cell = if !affordable {
                    3
                } else if selected {
                    1
                } else if hovered {
                    2
                } else {
                    0
                };
                if let Some(bg) = art.cell(TEMPLATE, 4, cell) {
                    frame.draw_all(&bg, [widget.rect.x, widget.rect.y]);
                }
                if let Some(thumb) = thumbnails.item(guid).and_then(|i| i.thumbnail.as_ref()) {
                    let half = if thumb.width > CELL {
                        thumb.width / 2
                    } else {
                        thumb.width
                    };
                    let src_x = if (selected || hovered) && thumb.width > CELL {
                        half
                    } else {
                        0
                    };
                    let dx = (CELL as i32 - half as i32) / 2;
                    let dy = (CELL as i32 - thumb.height as i32) / 2;
                    frame.draw(
                        thumb,
                        Rect::new(src_x as i32, 0, half as i32, thumb.height as i32),
                        [widget.rect.x + dx, widget.rect.y + dy],
                    );
                } else if let Some(icon) = thumbnails.icon(art, guid) {
                    frame.draw_all(&icon, [widget.rect.x, widget.rect.y]);
                }
            }
        }
    }

    if let Some(card) = &layout.popup {
        if let Some(sheet) = art.image(dialog::BACKGROUND) {
            dialog::draw_nine_slice(frame, sheet, card.rect);
        } else {
            frame.fill(card.rect, [20, 32, 92]);
            let border = [120, 148, 212];
            frame.fill(
                Rect::new(card.rect.x, card.rect.y, card.rect.width, 2),
                border,
            );
            frame.fill(
                Rect::new(
                    card.rect.x,
                    card.rect.y + card.rect.height - 2,
                    card.rect.width,
                    2,
                ),
                border,
            );
            frame.fill(
                Rect::new(card.rect.x, card.rect.y, 2, card.rect.height),
                border,
            );
            frame.fill(
                Rect::new(
                    card.rect.x + card.rect.width - 2,
                    card.rect.y,
                    2,
                    card.rect.height,
                ),
                border,
            );
        }
        if let Some(icon) = thumbnails.icon(art, card.guid) {
            frame.draw_all(&icon, [card.rect.x + 12, card.rect.y + 12]);
        }
        let text_x = card.rect.x + 178;
        if let Some(font) = art.font(12) {
            let header = card_header(&card.name, card.price);
            font.draw(frame, &header, [text_x, card.rect.y + 12], [235, 240, 255]);
        }
        if let Some(font) = art.font(10) {
            let max_w = (card.rect.width - 190).max(40);
            let mut y = card.rect.y + 32;
            let line_step = font.line_height + 2;
            let desc_lines = if card.description.is_empty() {
                Vec::new()
            } else {
                font.wrap(&card.description, max_w)
            };
            let mut rating_lines = Vec::new();
            for rating in &card.ratings {
                rating_lines.extend(font.wrap(rating, max_w));
            }
            let bottom = card.rect.y + card.rect.height - 4;
            for line in &desc_lines {
                if y + font.line_height <= bottom {
                    font.draw(frame, line, [text_x, y], [210, 224, 248]);
                }
                y += line_step;
            }
            if !desc_lines.is_empty() && !rating_lines.is_empty() {
                y += 4;
            }
            for line in &rating_lines {
                if y + font.line_height <= bottom {
                    font.draw(frame, line, [text_x, y], [248, 232, 168]);
                }
                y += line_step;
            }
        }
    }

    // A category button's text shows over it while the pointer is on it
    // (0x506765 gives the buttons their STR# 150/200-207/210 text). Where
    // the original puts the tip is not measured: here it is centered
    // above the button, as the Family Bin's are.
    if let Some([px, py]) = pointer
        && let Some(widget) = layout.widgets.iter().rev().find(|w| {
            matches!(w.kind, BuyWidgetKind::Button { .. })
                && !w.label.is_empty()
                && w.rect.contains(px, py)
        })
    {
        crate::neighborhood::draw_tooltip(
            frame,
            art,
            &widget.label,
            [widget.rect.x + widget.rect.width / 2, widget.rect.y - 18],
        );
    }
}
