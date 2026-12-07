//! The Build Mode panel layout: widgets, popups and hit testing.

use super::*;

/// One laid-out interactive widget on the Build Mode strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildWidget {
    pub rect: Rect,
    pub kind: BuildWidgetKind,
    pub command: Option<Command>,
    pub tooltip: Option<String>,
}

/// How a [`BuildWidget`] draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildWidgetKind {
    Button {
        id: i32,
        selected: bool,
        enabled: bool,
    },
    /// A catalog cell. Unlike Buy Mode, native Build Mode draws an item
    /// the family cannot afford in the normal cell (oracle `build-stairs`:
    /// the $2,699..$6,000 stairs at $2,542 funds); the purchase check
    /// happens on placement.
    Slot { item: BuildItemId, selected: bool },
}

/// Hover/selected popup card for a Build Mode catalog entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildPopup {
    pub rect: Rect,
    pub item: BuildItemId,
    pub name: String,
    pub price: i32,
    pub description: String,
}

/// One laid-out Build Mode Part 2 subtool or roof pattern/pitch control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildSubtoolWidget {
    pub rect: Rect,
    pub action: BuildSubtoolAction,
    pub resource_id: Option<i32>,
    pub roof_pattern: Option<usize>,
    pub selected: bool,
    pub affordable: bool,
    pub name: String,
    pub price: i32,
    pub description: String,
}

/// Hover popup card for a Build Mode Part 2 subtool or roof pattern/pitch control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildSubtoolPopup {
    pub rect: Rect,
    pub action: BuildSubtoolAction,
    pub resource_id: Option<i32>,
    pub roof_pattern: Option<usize>,
    pub name: String,
    pub price: i32,
    pub description: String,
}

/// Laid-out Build Mode strip widgets, Part 2 subtool/roof controls, and
/// optional popup cards.
#[derive(Debug, Clone, Default)]
pub struct BuildLayout {
    pub widgets: Vec<BuildWidget>,
    pub subtools: Vec<BuildSubtoolWidget>,
    pub popup: Option<BuildPopup>,
    pub subtool_popup: Option<BuildSubtoolPopup>,
    pub page: usize,
    pub total_pages: usize,
    pub tool_page: usize,
    pub total_tool_pages: usize,
}

impl BuildLayout {
    /// Whether this layout puts up the Build catalog's popup card, for a
    /// catalog entry ([`BuildLayout::popup`]) or a subtool or roof control
    /// ([`BuildLayout::subtool_popup`]). 1.91 shows both on the one
    /// `cWinCatalogPopup`: cWinArch's (`+0x15c`, shown from its hover at
    /// `0x500fdf`), which it hands to its Roof panel (`+0x124`,
    /// `0x500afc..0x500b02`; shown at `0x529c5e`).
    pub fn card_shown(&self) -> bool {
        self.popup.is_some() || self.subtool_popup.is_some()
    }

    pub fn covers(&self, point: [i32; 2]) -> bool {
        self.widgets
            .iter()
            .any(|w| w.rect.contains(point[0], point[1]))
            || self
                .subtools
                .iter()
                .any(|w| w.rect.contains(point[0], point[1]))
    }

    pub fn press(&self, point: [i32; 2]) -> Option<Command> {
        self.widgets
            .iter()
            .rev()
            .find(|w| w.rect.contains(point[0], point[1]))
            .and_then(|w| w.command.clone())
    }

    /// Hit-tests Build Mode Part 2 subtool/roof/narrow-tool-page controls.
    pub fn press_subtool(&self, point: [i32; 2]) -> Option<BuildSubtoolAction> {
        self.subtools
            .iter()
            .rev()
            .find(|w| w.rect.contains(point[0], point[1]))
            .map(|w| w.action)
    }
}

/// Lays out the Build Mode strip (`cWinArch`: Undo/Redo, 12 tool buttons,
/// right-hand 2×5 catalog strip, Terrain/Water/Roof subtools & patterns, and
/// optional popup card). On viewports narrower than 620 px, tool-button
/// columns paginate cleanly to the left of the catalog strip with zero overlap.
#[allow(clippy::too_many_arguments)]
pub fn layout(
    size: [i32; 2],
    catalog: &BuildCatalog,
    state: &BuildState,
    art: &Art,
    available_funds: i32,
    can_undo: bool,
    can_redo: bool,
    pointer: Option<[i32; 2]>,
) -> BuildLayout {
    let [width, height] = size.map(|v| v.clamp(0, 1 << 15));
    let strip_y = height - STRIP;
    let btn_size = |id: i32| -> [i32; 2] {
        art.cell(id, 4, 0)
            .map(|img| [img.width as i32, img.height as i32])
            .unwrap_or_else(|| match id {
                id::UNDO | id::REDO => [30, 24],
                _ => FALLBACK_BTN,
            })
    };
    let arrow_size = |id: i32| -> [i32; 2] {
        art.cell(id, 4, 0)
            .map(|img| [img.width as i32, img.height as i32])
            .unwrap_or([9, 49])
    };
    let pitch_size = |id: i32| -> [i32; 2] {
        art.cell(id, 4, 0)
            .map(|img| [img.width as i32, img.height as i32])
            .unwrap_or([26, 17])
    };

    let mut widgets = Vec::new();
    let mut subtools = Vec::new();

    // Undo / Redo buttons (`0x5005a3`, `0x50065b`).
    let [uw, uh] = btn_size(id::UNDO);
    let [rw, rh] = btn_size(id::REDO);
    let undo_right = UNDO_POS[0] + uw.max(rw);
    if UNDO_POS[0] + uw <= width {
        widgets.push(BuildWidget {
            rect: Rect::new(UNDO_POS[0], strip_y + UNDO_POS[1], uw, uh),
            kind: BuildWidgetKind::Button {
                id: id::UNDO,
                selected: false,
                enabled: can_undo,
            },
            command: can_undo.then_some(Command::Undo),
            tooltip: Some("Undo".into()),
        });
    }
    if REDO_POS[0] + rw <= width {
        widgets.push(BuildWidget {
            rect: Rect::new(REDO_POS[0], strip_y + REDO_POS[1], rw, rh),
            kind: BuildWidgetKind::Button {
                id: id::REDO,
                selected: false,
                enabled: can_redo,
            },
            command: can_redo.then_some(Command::Redo),
            tooltip: Some("Redo".into()),
        });
    }

    // Determine right-hand catalog/subtool grid geometry using measured art
    // sizes so narrow viewports never overlap tools, swatches, or page arrows.
    let cell = CELL as i32;
    let [prev_aw, prev_ah] = arrow_size(id::PREV_ARROW);
    let [next_aw, next_ah] = arrow_size(id::NEXT_ARROW);
    let is_roof = state.tool == Some(BuildTool::Roof);
    let has_right_grid = match state.tool {
        Some(BuildTool::Terrain) => true,
        Some(BuildTool::Water) => true,
        Some(BuildTool::Roof) => true,
        Some(tool) => !catalog.items_for(tool).is_empty(),
        None => false,
    };

    let max_pitch_w = RoofPitchPreset::ALL
        .iter()
        .map(|p| pitch_size(p.resource_id())[0])
        .max()
        .unwrap_or(26);
    let wide_roof_pitch_col_w = ROOF_PATTERN_DX.max(max_pitch_w + 4);
    let wide_roof_extra = if is_roof { wide_roof_pitch_col_w } else { 0 };
    let native_tools_right = TOOL_BUTTONS
        .iter()
        .map(|&(_, res_id, pos, _)| pos[0] + btn_size(res_id)[0])
        .max()
        .unwrap_or(538);

    let wide_next_arrow_x = (width - NEXT_ARROW_MARGIN)
        .min((width - next_aw).max(0))
        .max(0);
    let wide_grid_right = (width - GRID_RIGHT_MARGIN)
        .min(wide_next_arrow_x.max(0))
        .max(0);
    // `0x500e21..0x500e4e` puts the arrow at 546; an arrow wider than the
    // 12 px left before the grid moves left instead of overlapping it.
    let wide_prev_arrow_x = PREV_ARROW_X.min(GRID_LEFT - prev_aw);
    // The Roof panel puts its own previous-page arrow between the pitch
    // column and the patterns (`ROOF_PREV_DX`); one wider than that gap
    // takes the compact layout rather than a page with no way back.
    let roof_arrow_fits = ROOF_PANEL_DX + ROOF_PREV_DX + prev_aw <= wide_roof_pitch_col_w;
    let wide_fits = width >= NARROW_WIDTH
        && native_tools_right <= width
        && (!is_roof || roof_arrow_fits)
        && (!has_right_grid
            || (native_tools_right < wide_prev_arrow_x
                && wide_grid_right - GRID_LEFT >= cell + wide_roof_extra));
    let narrow = !wide_fits;

    // On narrow viewports, always reserve room for all 12 Build tools in a
    // compact 4×3 grid so the player can never be stranded in a Build tool
    // (even on 360 px or 400 px canvases where `hud.rs` dispatches `press()`).
    let (grid_left, grid_right, prev_arrow_x, next_arrow_x, pitch_col_w, pitch_btn_w) = if !narrow {
        (
            if has_right_grid { GRID_LEFT } else { width },
            wide_grid_right,
            wide_prev_arrow_x,
            wide_next_arrow_x,
            wide_roof_pitch_col_w,
            max_pitch_w,
        )
    } else {
        let next_x = (width - next_aw - 1).max(0);
        let right = (next_x - 1).max(0);
        let tools_left = (undo_right + 2).max(TOOL_STRIP_LEFT);
        let min_4x3_w = COMPACT_TOOL_COLS * COMPACT_TOOL_MIN_W + (COMPACT_TOOL_COLS - 1);
        let min_grid_left = tools_left + min_4x3_w + 2 + prev_aw + 1;
        let comfortable_tools_w = COMPACT_TOOL_COLS * 16 + (COMPACT_TOOL_COLS - 1) * TOOL_COL_GAP;

        let (p_col_w, p_btn_w) = if !is_roof {
            (0, 0)
        } else if right - cell - wide_roof_pitch_col_w >= min_grid_left {
            (wide_roof_pitch_col_w, max_pitch_w)
        } else {
            let compact_w = COMPACT_PITCH_MIN_W.min(max_pitch_w);
            (compact_w + 1, compact_w)
        };
        let roof_extra = if is_roof { p_col_w } else { 0 };

        let left = if !has_right_grid {
            width
        } else {
            let two_col = right - cell * 2 - roof_extra;
            let one_col = right - cell - roof_extra;
            if two_col >= tools_left + comfortable_tools_w + prev_aw + 6 {
                two_col
            } else if one_col >= min_grid_left {
                one_col
            } else {
                min_grid_left.min(right)
            }
        };
        let prev_x = (left - prev_aw - 1).max(0);
        (left, right, prev_x, next_x, p_col_w, p_btn_w)
    };

    // 12 Build Tool buttons (`0x6f2bf0`): exact native coordinates on wide
    // viewports; on narrow viewports compact all 12 tools directly into
    // `BuildWidget` (`Command::BuildTool`) strictly left of `prev_arrow_x` so
    // every tool stays reachable through `BuildLayout::press` without a pager.
    let tool_page = 0usize;
    let total_tool_pages = 1usize;
    if !narrow {
        for &(tool, res_id, pos, _) in &TOOL_BUTTONS {
            let [w, h] = btn_size(res_id);
            widgets.push(BuildWidget {
                rect: Rect::new(pos[0], strip_y + pos[1], w, h),
                kind: BuildWidgetKind::Button {
                    id: res_id,
                    selected: state.tool == Some(tool),
                    enabled: true,
                },
                command: Some(Command::BuildTool(tool)),
                tooltip: Some(catalog.tool_tip(tool).to_owned()),
            });
        }
    } else {
        let tools_left = (undo_right + 2).max(TOOL_STRIP_LEFT);
        let tools_right = if has_right_grid {
            (prev_arrow_x - 2).max(tools_left)
        } else {
            (width - 2).max(tools_left)
        };
        let avail_w = (tools_right - tools_left).max(0);
        let col_widths: [i32; 6] = std::array::from_fn(|ci| {
            let (top_i, bot_i) = TOOL_COLUMNS[ci];
            btn_size(TOOL_BUTTONS[top_i].1)[0].max(btn_size(TOOL_BUTTONS[bot_i].1)[0])
        });
        let total_6x2_w: i32 = col_widths.iter().sum::<i32>() + TOOL_COL_GAP * 5;
        let min_4x3_w = COMPACT_TOOL_COLS * COMPACT_TOOL_MIN_W + (COMPACT_TOOL_COLS - 1);

        if total_6x2_w <= avail_w {
            let mut x = tools_left;
            for (ci, &cw) in col_widths.iter().enumerate() {
                let (top_i, bot_i) = TOOL_COLUMNS[ci];
                for &(idx, row_y) in &[(top_i, 4), (bot_i, 52)] {
                    let (tool, res_id, _, _) = TOOL_BUTTONS[idx];
                    let [w, h] = btn_size(res_id);
                    let h = h.min(45);
                    if x + w <= tools_right {
                        widgets.push(BuildWidget {
                            rect: Rect::new(x, strip_y + row_y, w, h),
                            kind: BuildWidgetKind::Button {
                                id: res_id,
                                selected: state.tool == Some(tool),
                                enabled: true,
                            },
                            command: Some(Command::BuildTool(tool)),
                            tooltip: Some(catalog.tool_tip(tool).to_owned()),
                        });
                    }
                }
                x += cw + TOOL_COL_GAP;
            }
        } else if avail_w >= min_4x3_w {
            let gap = if avail_w >= COMPACT_TOOL_COLS * 14 + (COMPACT_TOOL_COLS - 1) * TOOL_COL_GAP
            {
                TOOL_COL_GAP
            } else {
                1
            };
            let row_gap = 2;
            let btn_w = (avail_w - (COMPACT_TOOL_COLS - 1) * gap) / COMPACT_TOOL_COLS;
            let btn_h = (STRIP - 4 - (COMPACT_TOOL_ROWS - 1) * row_gap) / COMPACT_TOOL_ROWS;
            for (idx, &(tool, res_id, _, _)) in TOOL_BUTTONS.iter().enumerate() {
                let col = (idx as i32) % COMPACT_TOOL_COLS;
                let row = (idx as i32) / COMPACT_TOOL_COLS;
                let x = tools_left + col * (btn_w + gap);
                let y = strip_y + 2 + row * (btn_h + row_gap);
                widgets.push(BuildWidget {
                    rect: Rect::new(x, y, btn_w, btn_h),
                    kind: BuildWidgetKind::Button {
                        id: res_id,
                        selected: state.tool == Some(tool),
                        enabled: true,
                    },
                    command: Some(Command::BuildTool(tool)),
                    tooltip: Some(catalog.tool_tip(tool).to_owned()),
                });
            }
        }
    }

    let mut page = state.page;
    let mut total_pages = 0;

    match state.tool {
        Some(BuildTool::Terrain) => {
            let entries: Vec<TerrainSubtoolEntry> = if catalog.terrain_subtools.is_empty() {
                TerrainSubtool::ALL
                    .into_iter()
                    .map(|subtool| TerrainSubtoolEntry {
                        subtool,
                        resource_id: subtool.resource_id(),
                        price: 1,
                        name: subtool.fallback_name().to_owned(),
                        description: String::new(),
                    })
                    .collect()
            } else {
                catalog.terrain_subtools.clone()
            };
            let cols = ((grid_right - grid_left) / cell).max(0) as usize;
            if cols > 0 {
                let per_page = cols * GRID_ROWS;
                total_pages = entries.len().div_ceil(per_page);
                page = if total_pages > 0 {
                    page.min(total_pages - 1)
                } else {
                    0
                };
                let start = page * per_page;
                for (slot, entry) in entries.iter().skip(start).take(per_page).enumerate() {
                    let col = (slot % cols) as i32;
                    let row = (slot / cols) as i32;
                    let rect = Rect::new(
                        grid_left + col * cell,
                        strip_y + GRID_TOP + row * cell,
                        cell,
                        cell,
                    );
                    subtools.push(BuildSubtoolWidget {
                        rect,
                        action: BuildSubtoolAction::Terrain(entry.subtool),
                        resource_id: Some(entry.resource_id),
                        roof_pattern: None,
                        selected: state.terrain_subtool == entry.subtool,
                        affordable: entry.price <= available_funds,
                        name: entry.name.clone(),
                        price: entry.price,
                        description: entry.description.clone(),
                    });
                }
                push_page_arrows(
                    &mut widgets,
                    page,
                    start + per_page < entries.len(),
                    prev_arrow_x,
                    next_arrow_x,
                    undo_right,
                    grid_left,
                    grid_right,
                    width,
                    strip_y + ARROW_Y,
                    [prev_aw, prev_ah],
                    [next_aw, next_ah],
                );
            }
        }
        Some(BuildTool::Water) => {
            let water_entries: Vec<WaterSubtoolEntry> = if catalog.water_subtools.is_empty() {
                WaterSubtool::ALL
                    .into_iter()
                    .map(|subtool| WaterSubtoolEntry {
                        subtool,
                        resource_id: subtool.resource_id(),
                        price: subtool.fallback_price(),
                        name: subtool.fallback_name().to_owned(),
                        description: String::new(),
                    })
                    .collect()
            } else {
                catalog.water_subtools.clone()
            };
            let obj_items = catalog.items_for(BuildTool::Water);
            let total_entries = water_entries.len() + obj_items.len();
            let cols = ((grid_right - grid_left) / cell).max(0) as usize;
            if cols > 0 {
                let per_page = cols * GRID_ROWS;
                total_pages = total_entries.div_ceil(per_page);
                page = if total_pages > 0 {
                    page.min(total_pages - 1)
                } else {
                    0
                };
                let start = page * per_page;
                for slot in 0..per_page {
                    let global_idx = start + slot;
                    if global_idx >= total_entries {
                        break;
                    }
                    let col = (slot % cols) as i32;
                    let row = (slot / cols) as i32;
                    let rect = Rect::new(
                        grid_left + col * cell,
                        strip_y + GRID_TOP + row * cell,
                        cell,
                        cell,
                    );
                    if global_idx < water_entries.len() {
                        let entry = &water_entries[global_idx];
                        subtools.push(BuildSubtoolWidget {
                            rect,
                            action: BuildSubtoolAction::Water(entry.subtool),
                            resource_id: Some(entry.resource_id),
                            roof_pattern: None,
                            selected: state.selected.is_none()
                                && state.water_subtool == entry.subtool,
                            affordable: entry.price <= available_funds,
                            name: entry.name.clone(),
                            price: entry.price,
                            description: entry.description.clone(),
                        });
                    } else {
                        let item = obj_items[global_idx - water_entries.len()];
                        widgets.push(BuildWidget {
                            rect,
                            kind: BuildWidgetKind::Slot {
                                item: item.id,
                                selected: state.selected == Some(item.id),
                            },
                            command: Some(Command::BuildItem(item.id)),
                            tooltip: None,
                        });
                    }
                }
                push_page_arrows(
                    &mut widgets,
                    page,
                    start + per_page < total_entries,
                    prev_arrow_x,
                    next_arrow_x,
                    undo_right,
                    grid_left,
                    grid_right,
                    width,
                    strip_y + ARROW_Y,
                    [prev_aw, prev_ah],
                    [next_aw, next_ah],
                );
            }
        }
        Some(BuildTool::Roof) => {
            // Left pitch column (Flat, Shallow, Medium, Steep) fitted cleanly
            // within the strip height using measured art dimensions.
            let pitch_x = if narrow {
                grid_left
            } else {
                grid_left + ROOF_PITCH_DX
            };
            if pitch_btn_w > 0 && grid_left + pitch_btn_w <= grid_right {
                let raw_heights: [i32; 4] =
                    std::array::from_fn(|i| pitch_size(ROOF_PITCH_ORDER[i].resource_id())[1]);
                let sum_h: i32 = raw_heights.iter().sum();
                let (mut py, gap, cap_h) = if sum_h + 9 <= STRIP - 10 {
                    (strip_y + 6, 3, i32::MAX)
                } else if sum_h + 3 <= STRIP - 4 {
                    (strip_y + 2, ((STRIP - 4 - sum_h) / 3).max(1), i32::MAX)
                } else {
                    (strip_y + 2, 1, ((STRIP - 4 - 3) / 4).max(1))
                };
                // The native tops (`ROOF_PITCH_Y`) when the measured
                // buttons fit between them and the strip's foot; otherwise
                // the fitted stack, so no two buttons share pixels.
                let native_tops = !narrow
                    && (0..4).all(|i| {
                        let next = ROOF_PITCH_Y.get(i + 1).copied().unwrap_or(STRIP);
                        ROOF_PITCH_Y[i] + raw_heights[i].min(cap_h) <= next
                    });
                for (i, preset) in ROOF_PITCH_ORDER.into_iter().enumerate() {
                    let [pw, _] = pitch_size(preset.resource_id());
                    let ph = raw_heights[i].min(cap_h);
                    if native_tops {
                        py = strip_y + ROOF_PITCH_Y[i];
                    }
                    subtools.push(BuildSubtoolWidget {
                        rect: Rect::new(pitch_x, py, pw.min(pitch_btn_w), ph),
                        action: BuildSubtoolAction::RoofPitch(preset),
                        resource_id: Some(preset.resource_id()),
                        roof_pattern: None,
                        selected: state.roof_pitch == preset,
                        affordable: true,
                        name: preset.label().to_owned(),
                        price: 0,
                        description: format!("Set roof slope pitch to {:.1}.", preset.pitch_f32()),
                    });
                    py += ph + gap;
                }
            }
            // Paginated `GameData/Roofs/*.bmp` pattern swatches, left of the
            // Next Page arrow.
            let pattern_left = grid_left + pitch_col_w;
            let pattern_top = strip_y + GRID_TOP + if narrow { 0 } else { ROOF_PATTERN_DY };
            let patterns = catalog.roof_patterns();
            let panel_x = grid_left + ROOF_PANEL_DX;
            // The native page that fits: 16 patterns, else the 800-wide 8.
            let native = (!narrow)
                .then(|| {
                    ROOF_PAGES.into_iter().find(|&(next_dx, cols)| {
                        let next_x = panel_x + next_dx;
                        pattern_left + cols as i32 * cell <= next_x && next_x + next_aw <= width
                    })
                })
                .flatten();
            let (cols, roof_prev_x, roof_next_x, roof_arrow_y, roof_grid_right) = match native {
                Some((next_dx, cols)) => (
                    cols,
                    panel_x + ROOF_PREV_DX,
                    panel_x + next_dx,
                    strip_y + ROOF_PANEL_DY + ROOF_ARROW_DY,
                    pattern_left + cols as i32 * cell,
                ),
                None => (
                    ((grid_right - pattern_left) / cell).max(0) as usize,
                    if narrow {
                        prev_arrow_x
                    } else {
                        pattern_left - prev_aw - 2
                    },
                    next_arrow_x,
                    strip_y + ARROW_Y,
                    grid_right,
                ),
            };
            if !patterns.is_empty() && cols > 0 {
                let per_page = cols * GRID_ROWS;
                total_pages = patterns.len().div_ceil(per_page);
                page = if total_pages > 0 {
                    page.min(total_pages - 1)
                } else {
                    0
                };
                let start = page * per_page;
                for (slot, entry) in patterns.iter().skip(start).take(per_page).enumerate() {
                    let col = (slot % cols) as i32;
                    let row = (slot / cols) as i32;
                    let rect = Rect::new(
                        pattern_left + col * cell,
                        pattern_top + row * cell,
                        cell,
                        cell,
                    );
                    subtools.push(BuildSubtoolWidget {
                        rect,
                        action: BuildSubtoolAction::RoofPattern(entry.index),
                        resource_id: None,
                        roof_pattern: Some(entry.index),
                        selected: state.roof_pattern == entry.index,
                        affordable: true,
                        name: entry.name.clone(),
                        price: 0,
                        description: format!("Roof texture ({})", entry.stem),
                    });
                }
                push_page_arrows(
                    &mut widgets,
                    page,
                    start + per_page < patterns.len(),
                    roof_prev_x,
                    roof_next_x,
                    undo_right,
                    pattern_left,
                    roof_grid_right,
                    width,
                    roof_arrow_y,
                    [prev_aw, prev_ah],
                    [next_aw, next_ah],
                );
            }
        }
        Some(tool) => {
            let items = catalog.items_for(tool);
            let cols = ((grid_right - grid_left) / cell).max(0) as usize;
            if !items.is_empty() && cols > 0 {
                let per_page = cols * GRID_ROWS;
                total_pages = items.len().div_ceil(per_page);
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
                        grid_left + col * cell,
                        strip_y + GRID_TOP + row * cell,
                        cell,
                        cell,
                    );
                    widgets.push(BuildWidget {
                        rect,
                        kind: BuildWidgetKind::Slot {
                            item: item.id,
                            selected: state.selected == Some(item.id),
                        },
                        command: Some(Command::BuildItem(item.id)),
                        tooltip: None,
                    });
                }
                push_page_arrows(
                    &mut widgets,
                    page,
                    start + per_page < items.len(),
                    prev_arrow_x,
                    next_arrow_x,
                    undo_right,
                    grid_left,
                    grid_right,
                    width,
                    strip_y + ARROW_Y,
                    [prev_aw, prev_ah],
                    [next_aw, next_ah],
                );
            }
        }
        None => {}
    }

    // Show popup card for hovered catalog slot (when hovering the strip).
    let hovered_item = pointer.and_then(|[px, py]| {
        widgets.iter().rev().find_map(|w| {
            if !w.rect.contains(px, py) {
                return None;
            }
            match w.kind {
                BuildWidgetKind::Slot { item, .. } => Some(item),
                BuildWidgetKind::Button { .. } => None,
            }
        })
    });
    let popup = hovered_item.and_then(|id| catalog.get(id)).map(|entry| {
        let rect = popup_rect(width, strip_y, &entry.description, art);
        BuildPopup {
            rect,
            item: entry.id,
            name: entry.name.clone(),
            price: entry.price,
            description: entry.description.clone(),
        }
    });

    // Show popup card for hovered Part 2 subtool or roof pattern/pitch control.
    let subtool_popup = if popup.is_none() {
        pointer.and_then(|[px, py]| {
            subtools
                .iter()
                .rev()
                .find(|w| {
                    w.rect.contains(px, py) && !matches!(w.action, BuildSubtoolAction::ToolPage(_))
                })
                .map(|w| BuildSubtoolPopup {
                    rect: popup_rect(width, strip_y, &w.description, art),
                    action: w.action,
                    resource_id: w.resource_id,
                    roof_pattern: w.roof_pattern,
                    name: w.name.clone(),
                    price: w.price,
                    description: w.description.clone(),
                })
        })
    } else {
        None
    };

    BuildLayout {
        widgets,
        subtools,
        popup,
        subtool_popup,
        page,
        total_pages,
        tool_page,
        total_tool_pages,
    }
}

#[allow(clippy::too_many_arguments)]
fn push_page_arrows(
    widgets: &mut Vec<BuildWidget>,
    page: usize,
    has_next: bool,
    prev_arrow_x: i32,
    next_arrow_x: i32,
    undo_right: i32,
    grid_left: i32,
    grid_right: i32,
    width: i32,
    arrow_y: i32,
    prev_size: [i32; 2],
    next_size: [i32; 2],
) {
    if page > 0 && prev_arrow_x >= undo_right && prev_arrow_x + prev_size[0] <= grid_left {
        widgets.push(BuildWidget {
            rect: Rect::new(prev_arrow_x, arrow_y, prev_size[0], prev_size[1]),
            kind: BuildWidgetKind::Button {
                id: id::PREV_ARROW,
                selected: false,
                enabled: true,
            },
            command: Some(Command::BuildPage(-1)),
            tooltip: None,
        });
    }
    if has_next && next_arrow_x >= grid_right && next_arrow_x + next_size[0] <= width {
        widgets.push(BuildWidget {
            rect: Rect::new(next_arrow_x, arrow_y, next_size[0], next_size[1]),
            kind: BuildWidgetKind::Button {
                id: id::NEXT_ARROW,
                selected: false,
                enabled: true,
            },
            command: Some(Command::BuildPage(1)),
            tooltip: None,
        });
    }
}

fn popup_rect(width: i32, strip_y: i32, description: &str, art: &Art) -> Rect {
    let card_x = 240.min(width);
    let card_w = (width - card_x).max(0);
    let max_w = (card_w - 100).max(40);
    let card_h = if let Some(font) = art.font(10) {
        let desc_lines = if description.is_empty() {
            0
        } else {
            font.wrap(description, max_w).len() as i32
        };
        let needed = 36 + desc_lines * (font.line_height + 2) + 10;
        needed.clamp(80, strip_y.max(80))
    } else {
        96.min(strip_y.max(0))
    };
    Rect::new(card_x, (strip_y - card_h).max(0), card_w, card_h)
}
