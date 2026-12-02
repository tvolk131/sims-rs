//! What Build Mode shows: the tool, its subtools and the page.

use super::*;

impl BuildState {
    pub fn reset(&mut self) {
        *self = Self {
            last_wall_style: 1,
            ..Self::default()
        };
    }

    /// Selects a Build Mode tool and resets paging, restoring or defaulting
    /// the tool's active catalog item (`0x501197`..`0x50149d`).
    pub fn select_tool(&mut self, tool: BuildTool, catalog: &BuildCatalog) {
        self.tool = Some(tool);
        self.page = 0;
        self.selected = match tool {
            BuildTool::Wall => {
                let style = if self.last_wall_style == 0 {
                    1
                } else {
                    self.last_wall_style
                };
                self.last_wall_style = style;
                Some(BuildItemId::WallStyle(style))
            }
            BuildTool::Floor => {
                let id = self.last_floor.or_else(|| catalog.default_floor());
                self.last_floor = id;
                id.map(BuildItemId::Floor)
            }
            BuildTool::Wallpaper => {
                let id = self.last_wallpaper.or_else(|| catalog.default_wallpaper());
                self.last_wallpaper = id;
                id.map(BuildItemId::Wallpaper)
            }
            BuildTool::Roof => {
                if !catalog.roof_patterns.is_empty() {
                    self.roof_pattern = self.roof_pattern.min(catalog.roof_patterns.len() - 1);
                } else {
                    self.roof_pattern = 0;
                }
                None
            }
            _ => None,
        };
    }

    /// Selects a catalog item inside the active tool.
    pub fn select_item(&mut self, item: BuildItemId) {
        self.selected = Some(item);
        match item {
            BuildItemId::WallStyle(style) => self.last_wall_style = style,
            BuildItemId::Floor(id) => self.last_floor = Some(id),
            BuildItemId::Wallpaper(id) => self.last_wallpaper = Some(id),
            BuildItemId::Object(_) => {}
        }
    }

    /// Applies a [`BuildSubtoolAction`] (Terrain subtool, Water/Pool subtool,
    /// Roof pitch preset, Roof pattern selection, or narrow-viewport tool page)
    /// and returns `true` when state changed.
    pub fn apply_subtool(&mut self, action: BuildSubtoolAction, catalog: &BuildCatalog) -> bool {
        match action {
            BuildSubtoolAction::Terrain(sub) => {
                let changed = self.tool != Some(BuildTool::Terrain)
                    || self.terrain_subtool != sub
                    || self.selected.is_some();
                self.tool = Some(BuildTool::Terrain);
                self.terrain_subtool = sub;
                self.selected = None;
                changed
            }
            BuildSubtoolAction::Water(sub) => {
                let changed = self.tool != Some(BuildTool::Water)
                    || self.water_subtool != sub
                    || self.selected.is_some();
                self.tool = Some(BuildTool::Water);
                self.water_subtool = sub;
                self.selected = None;
                changed
            }
            BuildSubtoolAction::RoofPitch(pitch) => {
                let changed = self.tool != Some(BuildTool::Roof) || self.roof_pitch != pitch;
                self.tool = Some(BuildTool::Roof);
                self.roof_pitch = pitch;
                self.selected = None;
                changed
            }
            BuildSubtoolAction::RoofPattern(idx) => {
                if idx >= catalog.roof_patterns.len() {
                    return false;
                }
                let changed = self.tool != Some(BuildTool::Roof) || self.roof_pattern != idx;
                self.tool = Some(BuildTool::Roof);
                self.roof_pattern = idx;
                self.selected = None;
                changed
            }
            BuildSubtoolAction::ToolPage(delta) => {
                let next = if delta < 0 {
                    self.tool_page.saturating_sub(delta.unsigned_abs() as usize)
                } else {
                    self.tool_page.saturating_add(delta as usize)
                };
                if next != self.tool_page {
                    self.tool_page = next;
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Advances the catalog strip page by `delta`.
    pub fn step_page(&mut self, delta: i32) -> bool {
        let next = if delta < 0 {
            self.page.saturating_sub(delta.unsigned_abs() as usize)
        } else {
            self.page.saturating_add(delta as usize)
        };
        if next != self.page {
            self.page = next;
            true
        } else {
            false
        }
    }
}
