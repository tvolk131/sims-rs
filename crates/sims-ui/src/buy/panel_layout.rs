//! The Buy Mode panel layout: widgets, popup cards and hit testing.

use super::*;

/// One laid-out element of the Buy Mode catalog strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuyWidget {
    pub rect: Rect,
    pub kind: BuyWidgetKind,
    pub command: Option<Command>,
    /// A category button's text ([`BuyCatalog::category_label`]), shown
    /// while the pointer is over it; empty for other widgets.
    pub label: String,
}

/// How a [`BuyWidget`] draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuyWidgetKind {
    /// A 4-cell UIGraphics button (normal, down/selected, hover, disabled).
    Button {
        id: i32,
        selected: bool,
        enabled: bool,
    },
    /// A 45×45 catalog thumbnail cell (`kCatalogTemplate` 4300 + object thumb).
    Slot {
        guid: u32,
        selected: bool,
        affordable: bool,
    },
}

/// Laid-out Buy Mode strip widgets, optional popup card, and optional sell
/// prompt (`0x487d7a` → `0x4cf90b` → `0x50a343`).
#[derive(Debug, Clone, Default)]
pub struct BuyLayout {
    pub widgets: Vec<BuyWidget>,
    pub popup: Option<PopupCard>,
    pub sell_prompt: Option<SellPrompt>,
    pub page: usize,
    pub total_pages: usize,
}

/// Selected item's popup description card (`cWinCatalogPopup`, `0x508342`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PopupCard {
    pub rect: Rect,
    pub guid: u32,
    pub name: String,
    pub price: i32,
    pub description: String,
    /// Formatted motive/skill rating entries (`0x50845d`, `STR# 160`).
    pub ratings: Vec<String>,
}

/// Active sell/dispose/cannot-delete prompt shown in the Buy Mode catalog strip
/// while holding an existing lot object (`0x487d7a` → `0x4cf90b` → `0x50a343`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SellPrompt {
    pub rect: Rect,
    pub guid: u32,
    pub name: String,
    pub refund: i32,
    pub can_delete: bool,
    pub lines: Vec<String>,
}

impl BuyLayout {
    /// Whether any interactive Buy Mode strip widget (or the active sell
    /// prompt target) covers `point`.
    /// The popup card is informational and mouse-transparent so moving into
    /// the house view immediately activates the placement tool (`0x487d3d`).
    pub fn covers(&self, point: [i32; 2]) -> bool {
        self.widgets
            .iter()
            .any(|w| w.rect.contains(point[0], point[1]))
            || self
                .sell_prompt
                .as_ref()
                .is_some_and(|p| p.rect.contains(point[0], point[1]))
    }

    /// Command emitted by pressing `point` inside the Buy Mode strip, if any.
    pub fn press(&self, point: [i32; 2]) -> Option<Command> {
        self.widgets
            .iter()
            .rev()
            .find(|w| w.rect.contains(point[0], point[1]))
            .and_then(|w| w.command.clone())
    }
}

/// Lays out the Buy Mode strip widgets and popup card for a canvas of `size`
/// (`0x506765`, `0x507288`, `0x508342`).
pub fn layout(
    size: [i32; 2],
    catalog: &BuyCatalog,
    state: &BuyState,
    art: &Art,
    available_funds: i32,
) -> BuyLayout {
    layout_with_sell(size, catalog, state, art, available_funds, None)
}

/// Lays out the Buy Mode strip widgets, popup card, or active Hand Tool
/// `cWinDisposePopup` (`0x487d7a` → `0x4cf90b` → `0x50a343`) for `size`.
pub fn layout_with_sell(
    size: [i32; 2],
    catalog: &BuyCatalog,
    state: &BuyState,
    art: &Art,
    available_funds: i32,
    sell: Option<&SellInfo>,
) -> BuyLayout {
    let [width, height] = size.map(|v| v.clamp(0, 1 << 15));
    let strip_y = height - STRIP;
    if let Some(info) = sell {
        return BuyLayout {
            widgets: Vec::new(),
            popup: None,
            sell_prompt: Some(layout_dispose_popup(size, &catalog.sell_labels, info)),
            page: state.page,
            total_pages: 0,
        };
    }
    let btn_size = |id: i32| -> [i32; 2] {
        art.cell(id, 4, 0)
            .map(|img| [img.width as i32, img.height as i32])
            .unwrap_or(FALLBACK_BTN)
    };
    let mut widgets = Vec::new();
    let mut page = state.page;
    let mut total_pages = 0;

    match state.category {
        None => {
            let coords = &ROOT_POSITIONS[state.zone.catalog(state.sort)];
            if state.zone == BuyZone::Residential {
                let bmps = match state.sort {
                    BuySort::ByFunction => &FUNC_CAT_BMPS,
                    BuySort::ByRoom => &ROOM_CAT_BMPS,
                };
                for i in 0..8 {
                    let id = bmps[i];
                    let [w, h] = btn_size(id);
                    widgets.push(BuyWidget {
                        rect: Rect::new(coords[i][0], strip_y + coords[i][1], w, h),
                        kind: BuyWidgetKind::Button {
                            id,
                            selected: false,
                            enabled: true,
                        },
                        command: Some(Command::BuyCategory(i)),
                        label: catalog.category_label(state, i),
                    });
                }
            } else {
                // 0x506765 hides root buttons 4 to 6 on a commercial lot
                // (`BuyLabels::shown`): its five buttons are columns 0 to 3
                // and 7, the bits of `COMMERCIAL_BITS`, each at its
                // column's point of the zone's own table.
                let bmps = commercial_cat_bmps(state.zone);
                let columns = state.zone.root_columns();
                for (i, (&id, &column)) in bmps.iter().zip(&columns).enumerate() {
                    let [w, h] = btn_size(id);
                    let pos = coords[column];
                    widgets.push(BuyWidget {
                        rect: Rect::new(pos[0], strip_y + pos[1], w, h),
                        kind: BuyWidgetKind::Button {
                            id,
                            selected: false,
                            enabled: true,
                        },
                        command: Some(Command::BuyCategory(i)),
                        label: catalog.category_label(state, column),
                    });
                }
            }
        }
        Some(cat) if cat < state.zone.category_count() => {
            let back_id = match state.zone {
                BuyZone::Residential => match state.sort {
                    BuySort::ByFunction => BACK_FUNC_BMPS[cat],
                    BuySort::ByRoom => BACK_ROOM_BMPS[cat],
                },
                zone => commercial_back_bmps(zone)[cat],
            };
            let [bw, bh] = btn_size(back_id);
            widgets.push(BuyWidget {
                rect: Rect::new(BACK_X, strip_y + (STRIP - bh) / 2, bw, bh),
                kind: BuyWidgetKind::Button {
                    id: back_id,
                    selected: false,
                    enabled: true,
                },
                command: Some(Command::BuyBack),
                label: String::new(),
            });

            for sub in 0..8 {
                let bmp = match state.zone {
                    BuyZone::Residential => match state.sort {
                        BuySort::ByFunction => match sub {
                            0..=3 => Some(FUNC_CAT_BMPS[cat] * 10 + sub as i32),
                            4 if cat == 7 => Some(SUBCAT_MISC_PETS),
                            5 if cat == 7 => Some(SUBCAT_MISC_MAGIC),
                            4 | 5 => None,
                            6 => Some(SUBCAT_OTHER),
                            _ => Some(SUBCAT_ALL),
                        },
                        BuySort::ByRoom => Some(ROOM_SUB_BMPS[sub]),
                    },
                    zone => Some(commercial_sub_bmps(zone)[sub]),
                };
                let Some(id) = bmp else {
                    continue;
                };
                let [w, h] = btn_size(id);
                let [x, y] = SUBCATEGORY_POSITIONS[state.zone.catalog(state.sort)][sub];
                widgets.push(BuyWidget {
                    rect: Rect::new(x, strip_y + y, w, h),
                    kind: BuyWidgetKind::Button {
                        id,
                        selected: state.subcategory == sub,
                        // 0x506765 reads `0x5050e4`'s availability matrices.
                        enabled: catalog.subcategory_enabled(state, sub),
                    },
                    command: Some(Command::BuySubcategory(sub)),
                    label: catalog.category_label(state, sub),
                });
            }

            let items = catalog.filtered(state);
            let grid_right = width - GRID_RIGHT_MARGIN;
            let cell = CELL as i32;
            let cols = ((grid_right - GRID_LEFT) / cell).max(1) as usize;
            let per_page = cols * GRID_ROWS;
            total_pages = if items.is_empty() {
                0
            } else {
                items.len().div_ceil(per_page)
            };
            if total_pages > 0 {
                page = page.min(total_pages - 1);
            } else {
                page = 0;
            }
            let start = page * per_page;
            for (slot, item) in items.iter().skip(start).take(per_page).enumerate() {
                let col = (slot % cols) as i32;
                let row = (slot / cols) as i32;
                let rect = Rect::new(
                    GRID_LEFT + col * cell,
                    strip_y + GRID_TOP + row * cell,
                    cell,
                    cell,
                );
                widgets.push(BuyWidget {
                    rect,
                    kind: BuyWidgetKind::Slot {
                        guid: item.guid,
                        selected: state.selected == Some(item.guid),
                        affordable: item.price <= available_funds,
                    },
                    command: Some(Command::BuyItem(item.guid)),
                    label: String::new(),
                });
            }

            if page > 0 {
                let [aw, ah] = btn_size(PREV_ARROW);
                widgets.push(BuyWidget {
                    rect: Rect::new(PREV_ARROW_X, strip_y + ARROW_Y, aw, ah),
                    kind: BuyWidgetKind::Button {
                        id: PREV_ARROW,
                        selected: false,
                        enabled: true,
                    },
                    command: Some(Command::BuyPage(-1)),
                    label: String::new(),
                });
            }
            if start + per_page < items.len() {
                let [aw, ah] = btn_size(NEXT_ARROW);
                widgets.push(BuyWidget {
                    rect: Rect::new(width - NEXT_ARROW_MARGIN, strip_y + ARROW_Y, aw, ah),
                    kind: BuyWidgetKind::Button {
                        id: NEXT_ARROW,
                        selected: false,
                        enabled: true,
                    },
                    command: Some(Command::BuyPage(1)),
                    label: String::new(),
                });
            }
        }
        _ => {}
    }

    let popup = state
        .selected
        .and_then(|guid| catalog.get(guid))
        .map(|item| {
            let card_x = 240.min(width);
            let card_w = (width - card_x).max(0);
            let ratings = catalog.rating_labels.format(item);
            // Native `0x50845d` places each formatted STR# 160 rating on its
            // own line and expands the popup card height past 127 px to fit
            // wrapped description lines plus all rating lines.
            let max_w = (card_w - 190).max(40);
            let card_h = if let Some(font) = art.font(10) {
                let desc_lines = if item.description.is_empty() {
                    0
                } else {
                    font.wrap(&item.description, max_w).len() as i32
                };
                let rating_lines: i32 = ratings
                    .iter()
                    .map(|r| font.wrap(r, max_w).len() as i32)
                    .sum();
                let line_step = font.line_height + 2;
                let ratings_gap = if desc_lines > 0 && rating_lines > 0 {
                    4
                } else {
                    0
                };
                let needed = 32 + (desc_lines + rating_lines) * line_step + ratings_gap + 10;
                needed.max(127).min(strip_y.max(0))
            } else {
                127.min(strip_y.max(0))
            };
            PopupCard {
                rect: Rect::new(card_x, (strip_y - card_h).max(0), card_w, card_h),
                guid: item.guid,
                name: item.name.clone(),
                price: item.price,
                description: item.description.clone(),
                ratings,
            }
        });

    BuyLayout {
        widgets,
        popup,
        sell_prompt: None,
        page,
        total_pages,
    }
}

fn commercial_cat_bmps(zone: BuyZone) -> &'static [i32; 5] {
    match zone {
        BuyZone::Downtown | BuyZone::Residential => &DOWNTOWN_CAT_BMPS,
        BuyZone::Vacation => &VACATION_CAT_BMPS,
        BuyZone::Community => &COMMUNITY_CAT_BMPS,
        BuyZone::StudioTown => &STUDIO_CAT_BMPS,
        BuyZone::MagicTown => &MAGIC_CAT_BMPS,
    }
}

fn commercial_back_bmps(zone: BuyZone) -> &'static [i32; 5] {
    match zone {
        BuyZone::Downtown | BuyZone::Residential => &BACK_DOWNTOWN_BMPS,
        BuyZone::Vacation => &BACK_VACATION_BMPS,
        BuyZone::Community => &BACK_COMMUNITY_BMPS,
        BuyZone::StudioTown => &BACK_STUDIO_BMPS,
        BuyZone::MagicTown => &BACK_MAGIC_BMPS,
    }
}

fn commercial_sub_bmps(zone: BuyZone) -> &'static [i32; 8] {
    match zone {
        BuyZone::Vacation => &VACATION_SUB_BMPS,
        BuyZone::Community => &COMMUNITY_SUB_BMPS,
        BuyZone::Downtown | BuyZone::StudioTown | BuyZone::MagicTown | BuyZone::Residential => {
            &DOWNTOWN_SUB_BMPS
        }
    }
}
