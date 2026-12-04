//! The interests and inventory sub-panels, and keeping their pages in range.

use super::*;

/// Native `cWinInterests` labels (`Live.iff STR# 140[1..=19]`, indexed `0..19`
/// matching `id::INTEREST_ICONS` `1600..=1618` and `household::INTEREST_WORDS`).
const INTEREST_LABELS: [&str; 19] = [
    "Travel",
    "Money",
    "Politics",
    "The 60's",
    "Weather",
    "Sports",
    "Music",
    "Outdoors",
    "Toys",
    "Aliens",
    "Pets",
    "School",
    "Exercise",
    "Food",
    "Parties",
    "Style",
    "Hollywood",
    "Technology",
    "Romance",
];
/// Adult interest indices in `cWinInterests` order (`0x51e26a..0x51e293`: 15 items).
pub(super) const ADULT_INTERESTS: [usize; 15] =
    [0, 1, 2, 3, 4, 5, 6, 7, 12, 13, 14, 15, 16, 17, 18];
/// Child interest indices in `cWinInterests` order (`0x51e26a..0x51e293`: 8 items).
pub(super) const CHILD_INTERESTS: [usize; 8] = [8, 9, 10, 11, 4, 5, 6, 7];

/// The Interests paging arrows' size.
const INTEREST_ARROW: [i32; 2] = [9, 49];
/// One interest cell's size; cells step by its width + 3 and height + 2.
const INTEREST_CELL: [i32; 2] = [120, 25];
/// Interest cell rows per column.
const INTEREST_ROWS: usize = 3;
/// The grid's origin in the panel, `(arrow_w + 4, title_h + 0x6f3af4 + 5)`
/// (`0x51f72b..0x51f742`, `0x51f8fc..0x51f913`).
const INTEREST_GRID: [i32; 2] = [INTEREST_ARROW[0] + 4, 18];

/// Computes `(per_page, pages)` for `cWinInterests` at `panel_width`
/// (`0x519251`, `0x519274`, `0x51e1cc`).
fn interests_grid_in_width(list_len: usize, panel_width: i32) -> (usize, usize) {
    let arrow_w = INTEREST_ARROW[0];
    let col_stride = INTEREST_CELL[0] + 3;
    let rows = INTEREST_ROWS;
    let left = INTEREST_GRID[0];
    let right = panel_width - arrow_w - 4;
    // 0x519251 / 0x519274: 2 columns (6/page) at 800 px (`panel.width == 280`),
    // 3 columns (9/page) at 1024 px (`panel.width == 504`), never exceeding
    // the columns that fit strictly inside `left..right` at intermediate widths
    // such as 880 px.
    let max_fit = ((right - left + 3) / col_stride).max(1) as usize;
    let cols = if panel_width <= 520 {
        max_fit.min(3)
    } else {
        max_fit
    };
    let per_page = (cols * rows).max(1);
    let pages = list_len.div_ceil(per_page).max(1);
    (per_page, pages)
}

/// Commits clamped `relations_page` (`0x51db4b`) and `interests_page`
/// (`0x51e1cc`) back into `controls` so switching from a longer list to a
/// shorter list and back does not jump back to the old out-of-range page.
pub fn clamp_pages(controls: &mut Controls, snapshot: &Snapshot, size: [i32; 2]) {
    if !controls.expanded || controls.mode != Mode::Live {
        return;
    }
    match controls.panel {
        Some(Panel::Relationships) => {
            let (_, page, _) = visible_relations(snapshot, controls, size);
            controls.relations_page = page as u32;
        }
        Some(Panel::Interests) => {
            if let Some(resident) = snapshot.selected_resident()
                && !resident.pet
            {
                let list_len = if resident.school_age {
                    CHILD_INTERESTS.len()
                } else {
                    ADULT_INTERESTS.len()
                };
                let extra = size[0].saturating_sub(800).max(0);
                let panel_width = SUBPANEL_WIDTH + extra;
                let (_, pages) = interests_grid_in_width(list_len, panel_width);
                controls.interests_page = (controls.interests_page as usize).min(pages - 1) as u32;
            }
        }
        _ => {}
    }
}

/// Lays out the Interests subpanel (`Panel::Interests`, `4505`, `0x50f3c0..0x50f6f0`,
/// `0x51e260..0x51e342`) with native `Interest*.bmp` icons, `InterestBars.BMP`
/// meters, and left/right paging arrows.
pub(super) fn interests(
    items: &mut Vec<Item>,
    panel: Rect,
    resident: &crate::household::Resident,
    controls: &Controls,
) {
    items.push(Item {
        rect: panel.offset(6, 2).with_size(100, 16),
        kind: Kind::Text {
            text: "Interests".into(),
            size: 11,
            rgb: LABEL,
            align: Align::Left,
        },
        command: None,
    });
    let list: &[usize] = if resident.school_age {
        &CHILD_INTERESTS
    } else {
        &ADULT_INTERESTS
    };
    let [arrow_w, arrow_h] = INTEREST_ARROW;
    let [cell_w, cell_h] = INTEREST_CELL;
    let col_stride = cell_w + 3;
    let row_stride = cell_h + 2;
    let rows = INTEREST_ROWS;
    // Both arrows are centred in the band below the grid top, the left one
    // at x 2 (`0x51f87d..0x51f8f7`).
    let [left, top] = INTEREST_GRID;
    let (per_page, pages) = interests_grid_in_width(list.len(), panel.width);
    let page = (controls.interests_page as usize).min(pages - 1);
    let arrow_y = top + (panel.height - arrow_h - top) / 2;
    if page > 0 {
        items.push(Item {
            rect: panel.offset(2, arrow_y).with_size(arrow_w, arrow_h),
            kind: Kind::Button {
                id: id::PAGE_BACK,
                cells: 4,
                selected: false,
            },
            command: Some(Command::InterestsPage((page - 1) as u32)),
        });
    }
    if (page + 1) * per_page < list.len() {
        items.push(Item {
            rect: panel
                .offset(panel.width - arrow_w - 2, arrow_y)
                .with_size(arrow_w, arrow_h),
            kind: Kind::Button {
                id: id::PAGE_ON,
                cells: 4,
                selected: false,
            },
            command: Some(Command::InterestsPage((page + 1) as u32)),
        });
    }
    for (slot, &idx) in list.iter().skip(page * per_page).take(per_page).enumerate() {
        let col = (slot / rows) as i32;
        let row = (slot % rows) as i32;
        let x = left + col * col_stride;
        let y = top + row * row_stride;
        let points = (resident.interests[idx] / 100).clamp(0, 10) as u8;
        items.push(Item {
            rect: panel.offset(x, y).with_size(cell_w, cell_h),
            kind: Kind::Interest {
                icon_id: id::INTEREST_ICONS[idx],
                points,
                label: INTEREST_LABELS[idx],
            },
            command: Some(Command::Help(Help::Interest(idx as u8))),
        });
    }
}

/// Native inventory sort tab buttons down the left edge of `Panel::Gifts`
/// (`0x51aa96..0x51ac9e`, 4-cell `20×20` buttons).
const INVENTORY_TABS: [(i32, InventoryTab); 3] = [
    (id::INVENTORY_GIFT_SORT, InventoryTab::Gifts),
    (id::INVENTORY_MAGIC_SORT, InventoryTab::Magic),
    (id::INVENTORY_OTHER_SORT, InventoryTab::Other),
];

/// Whether an inventory token kind belongs to `tab` (`0x51e3b4..0x51e440`:
/// kinds `0, 4, 5` -> Gifts, kind `7` -> Magic, kind `8` -> Other; internal
/// bookkeeping tokens such as kinds `1` and `3` are excluded).
pub fn inventory_kind_matches_tab(kind: i32, tab: InventoryTab) -> bool {
    match tab {
        InventoryTab::Gifts => matches!(kind, 0 | 4 | 5),
        InventoryTab::Magic => kind == 7,
        InventoryTab::Other => kind == 8,
    }
}

/// Lays out the Gifts / Inventory subpanel (`Panel::Gifts`, `4507`,
/// `0x51aa96..0x51ac9e`, `0x51e343..0x51e440`) with the three native sort tabs,
/// paging arrows, and item token slots.
pub(super) fn gifts(items: &mut Vec<Item>, panel: Rect, snapshot: &Snapshot, controls: &Controls) {
    let mut y = 6;
    let button_w = 20;
    for &(bmp_id, tab) in &INVENTORY_TABS {
        let rect = panel.offset(3, y).with_size(button_w, 20);
        y += 24;
        items.push(Item {
            rect,
            kind: Kind::Button {
                id: bmp_id,
                cells: 4,
                selected: controls.inventory_tab == tab,
            },
            command: Some(Command::ShowInventory(tab)),
        });
    }
    let shown: Vec<&InventoryEntry> = snapshot
        .inventory
        .iter()
        .filter(|entry| inventory_kind_matches_tab(entry.kind, controls.inventory_tab))
        .collect();
    let [arrow_w, arrow_h] = [9, 49];
    let cell_w = 45;
    let cell_h = 45;
    // 0x519262 / 0x51927e / 0x51e355: native `[esi + 0x450] - 1` yields 5 items
    // per page at 800 px (`panel.width == 280`) and 9 items per page at 1024 px
    // (`panel.width == 504`).
    let pitch_x = if panel.width <= 300 { 46 } else { 48 };
    let left = button_w + arrow_w + 6;
    let right = panel.width - arrow_w - 2;
    let fit = ((right - left + (pitch_x - cell_w)) / pitch_x).max(1) as usize;
    let per_page = if panel.width <= 520 && panel.width > 300 {
        fit.min(9)
    } else {
        fit
    };
    let pages = shown.len().div_ceil(per_page).max(1);
    let page = (controls.inventory_page as usize).min(pages - 1);
    let arrow_y = (panel.height - arrow_h) / 2;

    let selected_entry = controls
        .inventory_selected
        .and_then(|guid| shown.iter().copied().find(|e| e.guid == guid));
    let header = match selected_entry {
        Some(entry) => format!("{} (x{})", entry.name, entry.count),
        None => match controls.inventory_tab {
            InventoryTab::Gifts => "Inventory - Gifts".into(),
            InventoryTab::Magic => "Inventory - Magic".into(),
            InventoryTab::Other => "Inventory - Other".into(),
        },
    };
    items.push(Item {
        rect: panel.offset(left, 4).with_size((right - left).max(40), 16),
        kind: Kind::Text {
            text: header,
            size: 10,
            rgb: LABEL,
            align: Align::Left,
        },
        command: None,
    });

    if page > 0 {
        items.push(Item {
            rect: panel
                .offset(button_w + 4, arrow_y)
                .with_size(arrow_w, arrow_h),
            kind: Kind::Button {
                id: id::PAGE_BACK,
                cells: 4,
                selected: false,
            },
            command: Some(Command::InventoryPage((page - 1) as u32)),
        });
    }
    if (page + 1) * per_page < shown.len() {
        items.push(Item {
            rect: panel
                .offset(panel.width - arrow_w - 2, arrow_y)
                .with_size(arrow_w, arrow_h),
            kind: Kind::Button {
                id: id::PAGE_ON,
                cells: 4,
                selected: false,
            },
            command: Some(Command::InventoryPage((page + 1) as u32)),
        });
    }

    if shown.is_empty() {
        items.push(Item {
            rect: panel.offset(left, 40).with_size((right - left).max(40), 16),
            kind: Kind::Text {
                text: "No items".into(),
                size: 9,
                rgb: rgb565(0x8430),
                align: Align::Left,
            },
            command: None,
        });
        return;
    }

    for (idx, entry) in shown
        .iter()
        .skip(page * per_page)
        .take(per_page)
        .enumerate()
    {
        let x = left + pitch_x * idx as i32;
        let rect = panel.offset(x, 24).with_size(cell_w, cell_h);
        let is_selected = controls.inventory_selected == Some(entry.guid);
        items.push(Item {
            rect,
            kind: Kind::InventoryItem {
                entry: (*entry).clone(),
                selected: is_selected,
            },
            command: Some(Command::SelectInventoryItem(Some(entry.guid))),
        });
    }
}

/// Draws one native interest icon + 10-point bar (`0x50f475..0x50f580`).
pub(super) fn draw_interest(
    frame: &mut Frame,
    art: &Art,
    rect: Rect,
    icon_id: i32,
    points: u8,
    label: &str,
) {
    let icon_w = if let Some(icon) = art.image(icon_id) {
        frame.draw_all(icon, [rect.x, rect.y]);
        i32::try_from(icon.width).unwrap_or(75)
    } else {
        if let Some(font) = art.font(8) {
            font.draw(frame, label, [rect.x + 2, rect.y + 5], LABEL);
        }
        75
    };
    let bar_x = rect.x + icon_w + 5;
    let bar_y = rect.y + 5;
    let fill_w = i32::from(points.min(10)) * 4;
    if let Some(bg) = art.image(id::INTEREST_BARS_BG) {
        frame.draw_all(bg, [bar_x, bar_y]);
    } else {
        frame.fill(Rect::new(bar_x, bar_y, 40, 12), [24, 38, 76]);
    }
    if fill_w > 0 {
        if let Some(fg) = art.image(id::INTEREST_BARS) {
            let h = i32::try_from(fg.height).unwrap_or(16);
            let w = fill_w.min(i32::try_from(fg.width).unwrap_or(40));
            frame.draw(fg, Rect::new(0, 0, w, h), [bar_x, bar_y]);
        } else {
            frame.fill(Rect::new(bar_x, bar_y, fill_w, 12), GREEN);
        }
    }
}

/// Draws one inventory token slot inside `Panel::Gifts`: 45×45 catalog template
/// cell + object thumbnail + count badge (`xN`) + short name below.
pub(super) fn draw_inventory_item(
    frame: &mut Frame,
    art: &Art,
    thumbnails: Option<&Thumbnails>,
    rect: Rect,
    entry: &InventoryEntry,
    selected: bool,
    hovered: bool,
) {
    let cell = if selected {
        1
    } else if hovered {
        2
    } else {
        0
    };
    if let Some(bg) = art.cell(crate::thumbnail::TEMPLATE, 4, cell) {
        frame.draw_all(&bg, [rect.x, rect.y]);
    } else {
        let fill = if selected {
            [44, 96, 176]
        } else if hovered {
            [32, 68, 140]
        } else {
            [20, 42, 102]
        };
        frame.fill(rect, fill);
    }
    if let Some(thumbs) = thumbnails {
        if let Some(thumb) = thumbs.item(entry.guid).and_then(|i| i.thumbnail.as_ref()) {
            let cell_sz = crate::thumbnail::SIZE;
            let half = if thumb.width > cell_sz {
                thumb.width / 2
            } else {
                thumb.width
            };
            let src_x = if (selected || hovered) && thumb.width > cell_sz {
                half
            } else {
                0
            };
            let dx = (cell_sz as i32 - half as i32) / 2;
            let dy = (cell_sz as i32 - thumb.height as i32) / 2;
            frame.draw(
                thumb,
                Rect::new(src_x as i32, 0, half as i32, thumb.height as i32),
                [rect.x + dx, rect.y + dy],
            );
        } else if let Some(icon) = thumbs.icon(art, entry.guid) {
            let draw_w = (icon.width as i32).min(rect.width);
            let draw_h = (icon.height as i32).min(rect.height);
            frame.draw(&icon, Rect::new(0, 0, draw_w, draw_h), [rect.x, rect.y]);
        }
    }
    if let Some(font) = art.font(8).or_else(|| art.font(9)) {
        if entry.count > 1 {
            let badge = format!("x{}", entry.count);
            let bw = font.width(&badge) + 4;
            let bh = font.line_height.max(10);
            let bx = rect.x + rect.width - bw - 1;
            let by = rect.y + rect.height - bh - 1;
            frame.fill(Rect::new(bx, by, bw, bh), [8, 16, 44]);
            font.draw(frame, &badge, [bx + 2, by], [255, 232, 128]);
        }
        // Abbreviated item label centered directly beneath the 45×45 slot.
        let mut short = entry.name.clone();
        while !short.is_empty() && font.width(&short) > rect.width + 2 {
            short.pop();
        }
        if !short.is_empty() {
            let tw = font.width(&short);
            let tx = rect.x + (rect.width - tw) / 2;
            font.draw(frame, &short, [tx, rect.y + rect.height + 2], LABEL);
        }
    }
}
