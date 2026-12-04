//! Drawing the Build Mode panel.

use super::*;

/// Draws the Build Mode panel (`cWinArch`) widgets, swatches, and popup card.
pub fn draw(
    frame: &mut Frame,
    art: &Art,
    thumbnails: &Thumbnails,
    swatches: &BuildSwatches,
    layout: &BuildLayout,
    pointer: Option<[i32; 2]>,
) {
    draw_with_catalog(frame, art, thumbnails, swatches, None, layout, pointer);
}

/// Like [`draw`], also rendering decoded `GameData/Roofs/*.bmp` roof pattern
/// swatches from `catalog` when `BuildTool::Roof` is open.
pub fn draw_with_catalog(
    frame: &mut Frame,
    art: &Art,
    thumbnails: &Thumbnails,
    swatches: &BuildSwatches,
    catalog: Option<&BuildCatalog>,
    layout: &BuildLayout,
    pointer: Option<[i32; 2]>,
) {
    let strip_y = frame.height() as i32 - STRIP;
    // Draw Build Mode toothpick dividers if loaded (`0x1330`, `0x1331`).
    if let Some(left) = art.image(id::TOOTHPICK_LEFT) {
        frame.draw_all(left, [269, strip_y + 6]);
    }
    let native_wide = layout
        .widgets
        .iter()
        .any(|w| matches!(w.command, Some(Command::BuildTool(BuildTool::Hand))) && w.rect.x == 502);
    if native_wide
        && frame.width() as i32 >= NARROW_WIDTH
        && let Some(right) = art.image(id::TOOTHPICK_RIGHT)
    {
        frame.draw_all(right, [539, strip_y + 6]);
    }

    for widget in &layout.widgets {
        let hovered = pointer.is_some_and(|[px, py]| widget.rect.contains(px, py));
        match widget.kind {
            BuildWidgetKind::Button {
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
                    draw_image_fitted(frame, &img, widget.rect);
                }
            }
            BuildWidgetKind::Slot { item, selected } => {
                let cell = if selected {
                    1
                } else if hovered {
                    2
                } else {
                    0
                };
                if let Some(bg) = art.cell(TEMPLATE, 4, cell) {
                    frame.draw_all(&bg, [widget.rect.x, widget.rect.y]);
                }
                match item {
                    BuildItemId::Object(guid) => {
                        if let Some(thumb) =
                            thumbnails.item(guid).and_then(|i| i.thumbnail.as_ref())
                        {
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
                    BuildItemId::WallStyle(_)
                    | BuildItemId::Floor(_)
                    | BuildItemId::Wallpaper(_) => {
                        if let Some(swatch) = swatches.get(item) {
                            let dx = (CELL as i32 - swatch.width as i32) / 2;
                            let dy = (CELL as i32 - swatch.height as i32) / 2;
                            frame.draw_all(swatch, [widget.rect.x + dx, widget.rect.y + dy]);
                        }
                    }
                }
            }
        }
    }

    for sub in &layout.subtools {
        let hovered = pointer.is_some_and(|[px, py]| sub.rect.contains(px, py));
        let cell = if !sub.affordable {
            3
        } else if sub.selected {
            1
        } else if hovered {
            2
        } else {
            0
        };
        if let Some(pattern_idx) = sub.roof_pattern {
            if let Some(bg) = art
                .cell(id::ROOF_PATTERN_TEMPLATE, 4, cell)
                .or_else(|| art.cell(TEMPLATE, 4, cell))
            {
                frame.draw_all(&bg, [sub.rect.x, sub.rect.y]);
            }
            if let Some(swatch) = catalog
                .and_then(|c| c.roof_pattern(pattern_idx))
                .and_then(|r| r.swatch.as_ref())
            {
                let dx = (sub.rect.width - swatch.width as i32) / 2;
                let dy = (sub.rect.height - swatch.height as i32) / 2;
                frame.draw_all(swatch, [sub.rect.x + dx, sub.rect.y + dy]);
            }
        } else if let Some(res_id) = sub.resource_id {
            let is_square_slot = sub.rect.width == CELL as i32 && sub.rect.height == CELL as i32;
            // Terrain subtools are bare icons (oracle `build-terrain`).
            let bare = matches!(sub.action, BuildSubtoolAction::Terrain(_));
            if is_square_slot
                && !bare
                && let Some(bg) = art.cell(TEMPLATE, 4, cell)
            {
                frame.draw_all(&bg, [sub.rect.x, sub.rect.y]);
            }
            if let Some(img) = art.cell(res_id, 4, cell) {
                draw_image_fitted(frame, &img, sub.rect);
            }
        }
    }

    if let Some(card) = &layout.popup {
        draw_popup_card(
            frame,
            art,
            card.rect,
            &card.name,
            card.price,
            &card.description,
            |f, x, y| match card.item {
                BuildItemId::Object(guid) => {
                    if let Some(icon) = thumbnails.icon(art, guid) {
                        f.draw_all(&icon, [x, y]);
                    }
                }
                other => {
                    if let Some(swatch) = swatches.get(other) {
                        f.draw_all(swatch, [x + 4, y + 4]);
                    }
                }
            },
        );
    } else if let Some(card) = &layout.subtool_popup {
        draw_popup_card(
            frame,
            art,
            card.rect,
            &card.name,
            card.price,
            &card.description,
            |f, x, y| {
                if let Some(idx) = card.roof_pattern {
                    if let Some(swatch) = catalog
                        .and_then(|c| c.roof_pattern(idx))
                        .and_then(|r| r.swatch.as_ref())
                    {
                        f.draw_all(swatch, [x + 10, y + 10]);
                    }
                } else if let Some(res_id) = card.resource_id
                    && let Some(img) = art.cell(res_id, 4, 0)
                {
                    f.draw_all(&img, [x + 4, y + 4]);
                }
            },
        );
    }
}

fn draw_image_fitted(frame: &mut Frame, img: &Image, rect: Rect) {
    if rect.width <= 0 || rect.height <= 0 || img.width == 0 || img.height == 0 {
        return;
    }
    if img.width as i32 <= rect.width && img.height as i32 <= rect.height {
        let dx = (rect.width - img.width as i32) / 2;
        let dy = (rect.height - img.height as i32) / 2;
        frame.draw_all(img, [rect.x + dx, rect.y + dy]);
        return;
    }
    let scale = (rect.width as f32 / img.width as f32).min(rect.height as f32 / img.height as f32);
    let dst_w = ((img.width as f32 * scale).round() as u32).clamp(1, rect.width as u32);
    let dst_h = ((img.height as f32 * scale).round() as u32).clamp(1, rect.height as u32);
    let mut rgba = vec![0u8; dst_w as usize * dst_h as usize * 4];
    for dy in 0..dst_h {
        let sy = ((u64::from(dy) * u64::from(img.height)) / u64::from(dst_h))
            .min(u64::from(img.height - 1)) as u32;
        for dx in 0..dst_w {
            let sx = ((u64::from(dx) * u64::from(img.width)) / u64::from(dst_w))
                .min(u64::from(img.width - 1)) as u32;
            if let Some(px) = img.pixel(sx, sy) {
                let off = (dy as usize * dst_w as usize + dx as usize) * 4;
                rgba[off..off + 4].copy_from_slice(&px);
            }
        }
    }
    let scaled = Image {
        width: dst_w,
        height: dst_h,
        rgba,
    };
    let ox = (rect.width - dst_w as i32) / 2;
    let oy = (rect.height - dst_h as i32) / 2;
    frame.draw_all(&scaled, [rect.x + ox, rect.y + oy]);
}

fn draw_popup_card<F>(
    frame: &mut Frame,
    art: &Art,
    rect: Rect,
    name: &str,
    price: i32,
    description: &str,
    draw_icon: F,
) where
    F: FnOnce(&mut Frame, i32, i32),
{
    if let Some(sheet) = art.image(crate::dialog::BACKGROUND) {
        crate::dialog::draw_nine_slice(frame, sheet, rect);
    } else {
        frame.fill(rect, [20, 32, 92]);
        let border = [120, 148, 212];
        frame.fill(Rect::new(rect.x, rect.y, rect.width, 2), border);
        frame.fill(
            Rect::new(rect.x, rect.y + rect.height - 2, rect.width, 2),
            border,
        );
        frame.fill(Rect::new(rect.x, rect.y, 2, rect.height), border);
        frame.fill(
            Rect::new(rect.x + rect.width - 2, rect.y, 2, rect.height),
            border,
        );
    }
    draw_icon(frame, rect.x + 12, rect.y + 12);
    let text_x = rect.x + 84;
    if let Some(font) = art.font(12) {
        let header = format!("{name}    ${price}");
        font.draw(frame, &header, [text_x, rect.y + 12], [235, 240, 255]);
    }
    if let Some(font) = art.font(10) {
        let max_w = (rect.width - 96).max(40);
        let mut y = rect.y + 32;
        let step = font.line_height + 2;
        let bottom = rect.y + rect.height - 4;
        for line in font.wrap(description, max_w) {
            if y + font.line_height <= bottom {
                font.draw(frame, &line, [text_x, y], [210, 224, 248]);
            }
            y += step;
        }
    }
}
