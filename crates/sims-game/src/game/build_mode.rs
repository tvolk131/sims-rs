//! Build mode: tools, roofs, terrain, water, walls and floors.

use super::tool_sounds::{Limited, Tool};
use super::*;

/// OBJD words (`sims_vm` `factory::word`): the door type (+0x8a), the
/// group, the place in it (high byte x, low byte y; -1 for the catalog
/// master), the level in it (+0x70) and the lead flag (+0x7e).
const DOOR_TYPE: usize = 0x8a / 2;
const GROUP: usize = 10;
const SUB_INDEX: usize = 11;
const LEVEL: usize = 0x70 / 2;
const LEAD: usize = 0x7e / 2;

/// Whether `position` is on one of the lot's inner tiles (not its edge).
fn inner_tile(world: &sims_sim::World, [x, y, _]: [i32; 3]) -> bool {
    let last = i32::from(world.size) - 1;
    (1..last).contains(&(x >> 4)) && (1..last).contains(&(y >> 4))
}

/// The note when co-op refuses an object from a Build Mode list
/// ([`Game::select_build_item`]).
pub(super) const COOP_BUILD_LIST_REFUSED: &str =
    "Co-op cannot place objects from the Build Mode lists yet.";

impl Game {
    /// Build Mode with the Door Tool or the Window Tool chosen (`0x4cea33`:
    /// the control panel is in Build Mode and its tool, the button index
    /// `0x4cf12a` stores, is 8 or 9). The walls down or cut away then hide
    /// no door or window ([`sims_render::cutaway::Focus::door_or_window_tool`]).
    /// The lot cache keys on it, so a frame drawn with one value is never
    /// reused for the other, as 1.91 flushes its cache when either tool is
    /// chosen or left (`0x4cf0e6..0x4cf10a`).
    pub(super) fn door_or_window_tool(&self) -> bool {
        self.hud.controls.mode == Mode::Build
            && matches!(
                self.hud.build_state.tool,
                Some(BuildTool::Doors | BuildTool::Windows)
            )
    }

    pub(super) fn cutaway_tool(&self) -> Option<sims_render::Tool> {
        let mode = self.hud.controls.mode;
        if mode == Mode::Build && self.hud.build_state.tool == Some(BuildTool::Wallpaper) {
            return Some(sims_render::Tool::Wallpaper);
        }
        if !matches!(mode, Mode::Build | Mode::Buy) {
            return None;
        }
        let Some(cursor) = self.buy_cursor.as_ref() else {
            // In co-op the world holds nothing for the object placed until
            // its command runs: the marker stands for it.
            return self.coop_door_tool();
        };
        let catalog = self.lot.catalog();
        let definition = &catalog.objects[*catalog.by_guid.get(&cursor.guid)?];
        // OBJD +0x8a is exactly 1 for the types the object tool treats as doors.
        let words = self
            .lot
            .program()
            .master_definition(definition.resource, definition.chunk)
            .ok()??;
        if words[0x8a / 2] != 1 {
            return None;
        }
        let world = self.lot.world();
        let lead = |id| {
            world
                .objects
                .get(&id)
                .and_then(|o| o.multipart.as_ref())
                .and_then(|part| u16::try_from(part.parent).ok())
                .filter(|&parent| parent != 0)
                .unwrap_or(id)
        };
        let mut held = Some(lead(cursor.held));
        let mut tile_cursor = Some(lead(cursor.cursor));
        let mut parts = [None; sims_render::cutaway::DOOR_PARTS];
        let last = i32::from(world.size) - 1;
        let inner =
            |[x, y, _]: [i32; 3]| (1..last).contains(&(x >> 4)) && (1..last).contains(&(y >> 4));
        for part in &mut parts {
            let Some(id) = held else { break };
            let Some(object) = world.objects.get(&id) else {
                break;
            };
            // If the held part could not be placed, its matching cursor tile
            // still gives the intended position (0x48800c).
            let position = if inner(object.position) {
                Some(object.position)
            } else {
                tile_cursor
                    .and_then(|id| world.objects.get(&id))
                    .map(|o| o.position)
                    .filter(|&pos| inner(pos))
            };
            *part = position.map(|[x, y, level]| [x >> 4, y >> 4, level]);
            held = world.next_parts.get(&id).copied();
            tile_cursor = tile_cursor.and_then(|id| world.next_parts.get(&id).copied());
        }
        Some(sims_render::Tool::Door(parts))
    }

    /// [`Self::cutaway_tool`]'s door parts for the co-op marker: the same
    /// door test and tiles as for the held object outside co-op, from the
    /// placement the marker stands for, without changing the world.
    fn coop_door_tool(&self) -> Option<sims_render::Tool> {
        let preview = self.coop_buy_preview.as_ref()?;
        let catalog = self.lot.catalog();
        let definition = &catalog.objects[*catalog.by_guid.get(&preview.guid)?];
        let words = self
            .lot
            .program()
            .master_definition(definition.resource, definition.chunk)
            .ok()??;
        if words[DOOR_TYPE] != 1 {
            return None;
        }
        let tiles = self.coop_marker_part_tiles(
            preview.guid,
            preview.existing_object_id,
            preview.position,
            preview.facing,
        )?;
        let mut parts = [None; sims_render::cutaway::DOOR_PARTS];
        for (part, tile) in parts.iter_mut().zip(tiles) {
            *part = tile;
        }
        Some(sims_render::Tool::Door(parts))
    }

    /// The tile `[x >> 4, y >> 4, level]` of each part of the object the
    /// co-op marker (`coop_buy_preview`) stands for, in the order of the
    /// held chain (the lead first), or None for a part off the lot's inner
    /// tiles, as [`Self::cutaway_tool`] reads the held object outside
    /// co-op. Each part is where it would stand were `BuyObject { guid }`
    /// (a new object, `existing` None) or `MoveObject { object_id:
    /// existing }` to place it at `position` facing `facing`, as the
    /// commit places it, worked out from the shared world and the
    /// definitions without changing either:
    ///
    /// - The parts, in the order of the held chain: an existing object's
    ///   chain from its lead; for a new multi-tile object, the tiles its
    ///   group factory makes, lead first (`Interpreter::group_plan`).
    /// - Each part's offset from the lead: the difference of their places
    ///   in the group, turned to the facing (`Interpreter::update_offsets`).
    /// - The part held stands at `position` and the others at their
    ///   offsets from it (`Interpreter::put`): a new object holds its
    ///   lead, a moved one the tile picked up (`existing`).
    ///
    /// None when `existing` is gone, its chain has no lead, or `guid` has
    /// no definition.
    ///
    /// Public for the integration tests, which compare it with
    /// single-player's held chain on the open pack, whose catalog has no
    /// door.
    #[doc(hidden)]
    pub fn coop_marker_part_tiles(
        &self,
        guid: u32,
        existing: Option<u16>,
        position: [i32; 3],
        facing: i16,
    ) -> Option<Vec<Option<[i32; 3]>>> {
        let world = self.lot.world();
        // Each part's place in its group, lead first, and the held one's.
        let (places, held) = match existing {
            Some(id) => {
                let object = world.objects.get(&id)?;
                match object.multipart.as_ref() {
                    None => (vec![[0; 3]], [0; 3]),
                    Some(part) => {
                        let lead = u16::try_from(part.parent)
                            .ok()
                            .filter(|&parent| parent != 0)
                            .unwrap_or(id);
                        let mut places = Vec::new();
                        let mut at = Some(lead);
                        while let Some(id) = at {
                            let Some(group) = world
                                .objects
                                .get(&id)
                                .and_then(|o| o.multipart.as_ref())
                                .map(|p| p.group)
                            else {
                                break;
                            };
                            if places.len() > world.objects.len() {
                                break;
                            }
                            places.push(group);
                            at = world.next_parts.get(&id).copied();
                        }
                        (places, part.group)
                    }
                }
            }
            None => {
                let places = self.group_tile_places(guid)?;
                let held = places[0];
                (places, held)
            }
        };
        // A chain whose lead is gone (a saved lot can hold such a tile)
        // has no parts to show.
        let base = *places.first()?;
        let turn = |place: [i32; 3]| {
            let [x, y, z]: [i32; 3] = std::array::from_fn(|i| place[i].wrapping_sub(base[i]));
            let (x, y) = match facing.rem_euclid(8) {
                0 => (x, y),
                2 => (y.wrapping_neg(), x),
                4 => (x.wrapping_neg(), y.wrapping_neg()),
                6 => (y, x.wrapping_neg()),
                _ => (0, 0),
            };
            [x, y, z]
        };
        let selected = turn(held);
        Some(
            places
                .into_iter()
                .map(|place| {
                    let offset = turn(place);
                    let at = [
                        position[0]
                            .wrapping_sub(selected[0].wrapping_mul(16))
                            .wrapping_add(offset[0].wrapping_mul(16)),
                        position[1]
                            .wrapping_sub(selected[1].wrapping_mul(16))
                            .wrapping_add(offset[1].wrapping_mul(16)),
                        position[2]
                            .wrapping_sub(selected[2])
                            .wrapping_add(offset[2]),
                    ];
                    inner_tile(world, at).then(|| [at[0] >> 4, at[1] >> 4, at[2]])
                })
                .collect(),
        )
    }

    /// The places in their group of the tiles a new `guid` is made of, in
    /// the order its factory makes them (lead first), as
    /// `Interpreter::group_plan` takes them: the tiles of the master's file
    /// and group in the file's definition order, the lead (the first whose
    /// lead word is set, or else the one at the group's origin) first. A
    /// definition not in a group is one tile. None without a definition
    /// or a lead.
    fn group_tile_places(&self, guid: u32) -> Option<Vec<[i32; 3]>> {
        let catalog = self.lot.catalog();
        let definition = &catalog.objects[*catalog.by_guid.get(&guid)?];
        let library = self.lot.program().libraries.get(&definition.resource)?;
        let master = library.definitions.get(&definition.chunk)?;
        let group = master[GROUP];
        if group == 0 || master[SUB_INDEX] != -1 {
            return Some(vec![[0; 3]]);
        }
        let members: Vec<(u16, &[i16; sims_vm::DEFINITION_WORDS])> = library
            .definition_order
            .iter()
            .filter_map(|chunk| Some((*chunk, library.definitions.get(chunk)?)))
            .filter(|(_, words)| words[GROUP] == group)
            .collect();
        let lead = members
            .iter()
            .find(|(_, words)| words[LEAD] != 0)
            .or_else(|| {
                members
                    .iter()
                    .find(|(_, words)| words[SUB_INDEX] == 0 && words[LEVEL] == 0)
            })?;
        let place = |words: &[i16; sims_vm::DEFINITION_WORDS]| {
            let sub = words[SUB_INDEX];
            [
                i32::from(sub >> 8),
                i32::from(sub as u16 & 0xff),
                i32::from(words[LEVEL]),
            ]
        };
        Some(
            std::iter::once(lead)
                .chain(
                    members
                        .iter()
                        .filter(|(chunk, words)| *chunk != lead.0 && words[SUB_INDEX] != -1),
                )
                .map(|(_, words)| place(words))
                .collect(),
        )
    }

    /// The Build Mode panel state (active tool, page, selected item).
    pub fn build_state(&self) -> sims_ui::build::BuildState {
        self.hud.build_state
    }

    /// The Build Mode panel layout as last built.
    pub fn build_layout(&self) -> &sims_ui::build::BuildLayout {
        self.hud.build_layout()
    }

    /// Rebuilds the cached Build Mode panel layout for the current viewport and
    /// Undo/Redo availability.
    pub(super) fn layout_build(&mut self) {
        let can_undo = self.lot.can_undo();
        let can_redo = self.lot.can_redo();
        let sell = self.buy_sell_info();
        self.hud.layout_build(
            self.view.size,
            self.lot.world(),
            &self.assets,
            can_undo,
            can_redo,
        );
        self.hud.layout_dispose_popup(self.view.size, sell.as_ref());
    }

    /// Selects one of the 12 Build Mode tools (`cWinArch`, `0x501197`),
    /// managing `"Wall Cursor"` (`0x00000439`) activation/deactivation
    /// (`0x48b68b`, `0x48a66a`, `0x48a6e5`).
    pub fn select_build_tool(&mut self, tool: BuildTool) {
        self.cancel_buy();
        self.build_drag = None;
        self.build_preview_shape = None;
        self.terrain_hover_overlay = None;
        self.water_hover_overlay = None;
        let catalog = self.hud.ensure_build_catalog(&self.assets).clone();
        self.hud.build_state.select_tool(tool, &catalog);
        // The Door and Window Tools leave the Roof view for walls up: the
        // tool setter (`0x4cf0c9`) calls `0x4cef10(1, 1)` when the new tool
        // is 8 or 9 and the wall/roof radio (`+0x48`) is 8 (`0x4cf10f..
        // 0x4cf120`), as a press on Walls Up does. The view is this
        // player's own, in co-op too.
        if matches!(tool, BuildTool::Doors | BuildTool::Windows) && self.roof_view {
            self.view.camera.walls = Walls::Up;
            self.roof_view = false;
            self.hud.set_roof_view(false);
        }
        if self.coop.is_active() {
            // Never open or close the VM `"Wall Cursor"` object out-of-band in
            // co-op mode; Build previews remain purely local until lockstep commit.
            if matches!(
                tool,
                BuildTool::Terrain | BuildTool::Water | BuildTool::Roof
            ) {
                self.note = Some(
                    "Terrain, Water/Pool, and Roof tools are not yet supported in co-op mode."
                        .into(),
                );
            } else if tool == BuildTool::Roof {
                self.sync_build_roof_ui();
            }
            self.layout_build();
            return;
        }
        match tool {
            BuildTool::Wall => {
                let mode = self.current_wall_drag_mode().cursor_mode();
                self.open_wall_cursor(mode);
            }
            BuildTool::Wallpaper => {
                self.open_wall_cursor(2);
            }
            BuildTool::Roof => {
                self.close_wall_cursor();
                self.sync_build_roof_ui();
            }
            _ => {
                self.close_wall_cursor();
            }
        }
        // 1.91 opens every object catalog tool with its first item picked up
        // (oracle `build-doors/windows/stairs/fireplace/plants.png` all show
        // slot 0 in the selected state). Skip it when the item is not
        // affordable so a tool click never plays the error sound.
        if matches!(
            tool,
            BuildTool::Doors
                | BuildTool::Windows
                | BuildTool::Stairs
                | BuildTool::Fireplace
                | BuildTool::Plants
        ) && self.hud.build_state.selected.is_none()
            && let Some(first) = catalog.items_for(tool).first()
            && (first.price <= 0 || first.price <= sims_vm::available_funds(self.lot.world()))
        {
            self.select_build_item(first.id);
        }
        self.layout_build();
        self.refresh_world();
    }

    /// Applies a Build Mode Part 2 subtool button or roof pattern/pitch selection
    /// (`Terrain`, `Water`/`Pool`, `RoofPitch`, `RoofPattern`, or narrow-viewport `ToolPage`).
    pub fn apply_build_subtool(&mut self, action: BuildSubtoolAction) -> bool {
        if self.hud.controls.mode != Mode::Build {
            return false;
        }
        let catalog = self.hud.ensure_build_catalog(&self.assets).clone();
        if self.coop.is_active()
            && matches!(
                action,
                BuildSubtoolAction::RoofPitch(_)
                    | BuildSubtoolAction::RoofPattern(_)
                    | BuildSubtoolAction::Terrain(_)
                    | BuildSubtoolAction::Water(_)
            )
        {
            self.note = Some(
                "Terrain, Water/Pool, and Roof tools are not yet supported in co-op mode.".into(),
            );
            self.hud.play(crate::hud::ERROR);
            self.layout_build();
            return false;
        }
        let state_changed = self.hud.build_state.apply_subtool(action, &catalog);
        match action {
            BuildSubtoolAction::Terrain(_) | BuildSubtoolAction::Water(_) => {
                self.cancel_buy();
                self.build_drag = None;
                self.build_preview_shape = None;
                self.terrain_hover_overlay = None;
                self.water_hover_overlay = None;
                self.close_wall_cursor();
                self.hud.play(crate::hud::CLICK);
            }
            BuildSubtoolAction::RoofPitch(preset) => {
                self.cancel_buy();
                self.build_drag = None;
                self.build_preview_shape = None;
                self.terrain_hover_overlay = None;
                self.water_hover_overlay = None;
                self.close_wall_cursor();
                let plan = sims_vm::plan_roof_pitch_with_base(
                    self.lot.world(),
                    &self.base_roof,
                    vm_roof_pitch(preset),
                );
                if plan.valid {
                    match self.lot.build_commit_roof(&plan) {
                        Ok(true) => {
                            self.dirty = true;
                            self.hud.play(crate::hud::CLICK);
                        }
                        Ok(false) => {}
                        Err(e) => {
                            self.note = Some(format!("Roof pitch change failed: {e}"));
                            self.hud.play(crate::hud::ERROR);
                        }
                    }
                } else {
                    self.hud.play(crate::hud::CLICK);
                }
                self.sync_build_roof_ui();
                // A pitch press shows the roof (`0x529d93..0x529db1`:
                // `0x56f0e9`, then `0x4cef10(8, 0)`), whether it changed
                // the pitch or not.
                self.set_roof_view(true);
            }
            BuildSubtoolAction::RoofPattern(idx) => {
                self.cancel_buy();
                self.build_drag = None;
                self.build_preview_shape = None;
                self.terrain_hover_overlay = None;
                self.water_hover_overlay = None;
                self.close_wall_cursor();
                if let Some(pat) = catalog.roof_patterns().get(idx) {
                    let plan = sims_vm::plan_roof_pattern_with_base(
                        self.lot.world(),
                        &self.base_roof,
                        &pat.stem,
                    );
                    if plan.valid {
                        match self.lot.build_commit_roof(&plan) {
                            Ok(true) => {
                                self.dirty = true;
                                self.hud.play(crate::hud::CLICK);
                            }
                            Ok(false) => {}
                            Err(e) => {
                                self.note = Some(format!("Roof pattern change failed: {e}"));
                                self.hud.play(crate::hud::ERROR);
                            }
                        }
                    } else {
                        self.hud.play(crate::hud::CLICK);
                    }
                    // A press on a listed pattern shows the roof
                    // (`0x529e37..0x529e7e`: `0x4cef10(8, 0)`).
                    self.set_roof_view(true);
                }
                self.sync_build_roof_ui();
            }
            BuildSubtoolAction::ToolPage(_) => {
                self.hud.play(crate::hud::CLICK);
            }
        }
        self.layout_build();
        state_changed
    }

    /// Synchronizes `hud.build_state`'s Roof pitch & pattern index from the lot's
    /// live roof state (or `HOUS 0` baseline) so the UI and Undo/Redo always match.
    pub(super) fn sync_build_roof_ui(&mut self) {
        let state = self.lot.roof_state_with_base(&self.base_roof);
        self.hud.build_state.roof_pitch = ui_roof_pitch_preset(state.pitch);
        let catalog = self.hud.ensure_build_catalog(&self.assets);
        let target = state.pattern.trim().to_ascii_lowercase();
        let target_stem = target.strip_suffix(".bmp").unwrap_or(target.as_str());
        if let Some(idx) = catalog.roof_patterns().iter().position(|p| {
            let stem = p.stem.trim().to_ascii_lowercase();
            let s = stem.strip_suffix(".bmp").unwrap_or(stem.as_str());
            s == target_stem
        }) {
            self.hud.build_state.roof_pattern = idx;
        }
    }

    /// The house view's roof drawing: the lot's roof pattern and pitch,
    /// over the floors shown only.
    pub(super) fn roof_preview_config(&self) -> RoofPreviewConfig {
        let state = self.lot.roof_state_with_base(&self.base_roof);
        RoofPreviewConfig {
            pattern_name: state.pattern,
            style: RoofStyle::Hip,
            pitch: render_roof_pitch(state.pitch),
            custom_slope: None,
            level: None,
            // 1.91 draws the roofs of the floors shown only (`0x4ad41b..
            // 0x4ad44c`): from the ground floor, a second storey's roof is
            // not drawn, as the second storey itself is not.
            top_level: Some(self.view.camera.level),
            footprint: None,
            // Roofs are lit only at High Character Detail (`0x56f28c`).
            lit: self.hud.controls.options.graphics.character_detail
                == sims_ui::command::DetailLevel::High,
        }
    }

    pub(super) fn draw_roof_preview(&mut self) {
        if self.roof_catalog.is_none() {
            if let Ok(cat) = RoofCatalog::load(self.hud.install()) {
                self.roof_catalog = Some(cat);
            } else {
                return;
            }
        }
        let Some(catalog) = self.roof_catalog.as_ref() else {
            return;
        };
        let config = self.roof_preview_config();
        let _ = render_build::draw_roof_preview_from_catalog(
            &self.lot_shape,
            &self.view.camera,
            catalog,
            &config,
            &mut self.canvas,
        );
    }

    pub(super) fn current_terrain_mode(&self) -> TerrainMode {
        match self.hud.build_state.terrain_subtool {
            TerrainSubtool::Raise => {
                if self.ctrl_held {
                    TerrainMode::Lower
                } else {
                    TerrainMode::Raise
                }
            }
            TerrainSubtool::Lower => {
                if self.ctrl_held {
                    TerrainMode::Raise
                } else {
                    TerrainMode::Lower
                }
            }
            TerrainSubtool::Level => {
                if self.shift_held {
                    TerrainMode::LevelAverage
                } else {
                    TerrainMode::Level
                }
            }
            TerrainSubtool::Grass => {
                if self.ctrl_held {
                    TerrainMode::RemoveGrass
                } else {
                    TerrainMode::RestoreGrass
                }
            }
        }
    }

    pub(super) fn current_water_mode(&self) -> WaterMode {
        if self.ctrl_held {
            WaterMode::Remove
        } else {
            WaterMode::Paint
        }
    }

    pub(super) fn current_pool_mode(&self) -> PoolMode {
        if self.ctrl_held {
            PoolMode::Demolish
        } else {
            PoolMode::Dig
        }
    }

    /// Steps the Build Mode catalog grid page by `delta`.
    pub fn page_build(&mut self, delta: i32) -> bool {
        if self.hud.controls.mode != Mode::Build || !self.hud.controls.expanded {
            return false;
        }
        let changed = self.hud.build_state.step_page(delta);
        self.layout_build();
        changed
    }

    /// Selects a Build Mode catalog entry (wall/fence style, floor, wallpaper,
    /// or door/window/column/stair/fireplace/plant object).
    pub fn select_build_item(&mut self, item: BuildItemId) {
        self.cancel_buy();
        self.build_drag = None;
        self.build_preview_shape = None;
        self.hud.build_state.select_item(item);
        match item {
            BuildItemId::WallStyle(_) => {
                let mode = self.current_wall_drag_mode().cursor_mode();
                self.open_wall_cursor(mode);
            }
            BuildItemId::Wallpaper(_) => {
                self.open_wall_cursor(2);
            }
            BuildItemId::Floor(_) => {
                self.close_wall_cursor();
            }
            // Co-op buys a new object with `BuyBuildEdit::BuyObject`, which
            // every peer refuses unless its issuer is in Buy Mode (Protocol
            // 12). A Build list object (a door, a window, stairs) is never
            // in the Buy catalog, so co-op refuses it here, as an object
            // the household cannot afford, rather than show a preview no
            // peer would place.
            BuildItemId::Object(_) if self.coop.is_active() => {
                self.close_wall_cursor();
                self.play_limited(Tool::Move, Limited::Error);
                self.buy_selected = None;
                self.hud.build_state.selected = None;
                self.note = Some(COOP_BUILD_LIST_REFUSED.into());
            }
            BuildItemId::Object(guid) => {
                self.close_wall_cursor();
                let price = self
                    .hud
                    .ensure_build_catalog(&self.assets)
                    .get(item)
                    .map(|e| e.price);
                let funds = sims_vm::available_funds(self.lot.world());
                match price {
                    Some(p) if p <= 0 || p <= funds => {
                        self.buy_selected = Some(guid);
                    }
                    // As the Buy catalog (`0x5066b2..0x5066c3`).
                    Some(_) => {
                        self.play_limited(Tool::Move, Limited::Error);
                        self.buy_selected = None;
                        self.hud.build_state.selected = None;
                    }
                    None => {
                        self.buy_selected = None;
                    }
                }
            }
        }
        self.layout_build();
        self.refresh_world();
    }

    pub(super) fn open_wall_cursor(&mut self, mode: i16) {
        if self.coop.is_active_or_starting() {
            return;
        }
        if let Some(mut cur) = self.wall_cursor.take() {
            if cur.mode != mode {
                let pos = cur.position;
                let _ = self.lot.build_cursor_move(&mut cur, pos, None, Some(mode));
                self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
            }
            self.wall_cursor = Some(cur);
            return;
        }
        match self.lot.build_cursor_open(mode) {
            Ok(cursor) => {
                self.wall_cursor = Some(cursor);
                self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
            }
            Err(e) => self.note = Some(format!("Could not open Wall Cursor: {e}")),
        }
    }

    pub(super) fn close_wall_cursor(&mut self) {
        if self.coop.is_active() {
            self.wall_cursor = None;
            return;
        }
        if let Some(cursor) = self.wall_cursor.take() {
            if let Err(e) = self.lot.build_cursor_close(&cursor) {
                self.note = Some(format!("Could not close Wall Cursor: {e}"));
            }
            self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
        } else {
            let _ = self.lot.build_cursor_close_active();
            self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
        }
    }

    pub(super) fn current_wall_drag_mode(&self) -> WallDragMode {
        match (self.shift_held, self.ctrl_held) {
            (false, false) => WallDragMode::Build,
            (false, true) => WallDragMode::Demolish,
            (true, false) => WallDragMode::RoomBox,
            (true, true) => WallDragMode::RoomBoxDemolish,
        }
    }

    pub(super) fn current_floor_drag_mode(&self) -> FloorDragMode {
        match (self.shift_held, self.ctrl_held) {
            (false, false) => FloorDragMode::Lay,
            (false, true) => FloorDragMode::Remove,
            (true, false) => FloorDragMode::RoomFillLay,
            (true, true) => FloorDragMode::RoomFillRemove,
        }
    }

    pub(super) fn current_wallpaper_drag_mode(&self) -> WallpaperDragMode {
        match (self.shift_held, self.ctrl_held) {
            (false, false) => WallpaperDragMode::Apply,
            (false, true) => WallpaperDragMode::Strip,
            (true, false) => WallpaperDragMode::RoomFillApply,
            (true, true) => WallpaperDragMode::RoomFillStrip,
        }
    }

    /// The rotation the Wall tool rounds its corner in (`0x48b717`): the
    /// view the player sees, since 1.91 rounds the cursor in view space
    /// before it turns the corner back to the lot. Offline that is the
    /// lot's view rotation, which follows the camera
    /// ([`Game::sync_view`]). In co-op the lot's rotation is not synced
    /// (its peers plan wall edits in rotation 0), so the camera's own is
    /// used. The corner it gives is a lot corner either way, the same on
    /// every peer, so only the rounding of a half-tile tie depends on it.
    pub(super) fn wall_snap_rotation(&self) -> u8 {
        if self.coop.is_active() {
            self.view.camera.rotation
        } else {
            self.lot.view_rotation()
        }
    }

    pub(super) fn unproject_build_fine(&self, point: [i32; 2]) -> [i32; 2] {
        let at = [point[0] - pick::ORIGIN_COLUMN, point[1]];
        sims_render::unproject_terrain(&self.lot_shape, &self.view.camera, at)
            .unwrap_or_else(|| self.view.camera.unproject_fine(at))
    }

    /// Computes which diagonal half (`0` or `1`) of tile `(tx, ty)` the fine
    /// coordinates `(fx, fy)` fall into for a split diagonal floor tile.
    pub(super) fn split_half_at(&self, fine: [i32; 2], tx: i32, ty: i32, level: u8) -> Option<u8> {
        let level_idx = usize::from(level.saturating_sub(1)).min(1);
        let size = self.lot_shape.size;
        if tx < 0 || ty < 0 || tx as usize >= size || ty as usize >= size {
            return None;
        }
        let segs = self.lot_shape.levels[level_idx].walls
            [sims_render::Lot::cell(tx as usize, ty as usize)]
        .segments;
        let lx = fine[0] - tx * 16;
        let ly = fine[1] - ty * 16;
        if (segs & WALL_DESCENDING) != 0 {
            Some(u8::from(lx + ly >= 16))
        } else if (segs & WALL_ASCENDING) != 0 {
            Some(u8::from(lx > ly))
        } else {
            None
        }
    }

    /// Screen-space front-facing wall quad hit-test for the Wallpaper tool
    /// (`cNewWallpaperTool::HitTest` `0x48a709`), accurate across all 3 zooms
    /// and 4 camera rotations.
    pub(super) fn pick_wall_face(&self, point: [i32; 2]) -> Option<WallFace> {
        let level = u8::try_from(self.view.camera.level)
            .unwrap_or(1)
            .clamp(1, 2);
        let level_idx = usize::from(level - 1);
        let active = self.lot_shape.size;
        if active < 2 {
            return None;
        }
        let wall_h = match (self.view.camera.walls, self.view.camera.zoom) {
            (Walls::Down, sims_render::Zoom::Far) => 6,
            (Walls::Down, sims_render::Zoom::Medium) => 12,
            (Walls::Down, sims_render::Zoom::Near) => 23,
            (_, sims_render::Zoom::Far) => 29,
            (_, sims_render::Zoom::Medium) => 58,
            (_, sims_render::Zoom::Near) => 116,
        };
        let walls = &self.lot_shape.levels[level_idx].walls;
        let lvl = i32::from(level);
        // Gather candidate tiles around the ground unprojections at heights
        // `0..=wall_h` so clicks anywhere on a standing wall are included.
        let mut candidates = BTreeSet::new();
        for dy in [0, wall_h / 3, (wall_h * 2) / 3, wall_h] {
            let fine = self.unproject_build_fine([point[0], point[1] + dy]);
            let cx = fine[0] >> 4;
            let cy = fine[1] >> 4;
            for ox in -2..=2 {
                for oy in -2..=2 {
                    let tx = cx + ox;
                    let ty = cy + oy;
                    if tx >= 1 && ty >= 1 && (tx as usize) < active && (ty as usize) < active {
                        candidates.insert((tx as usize, ty as usize));
                    }
                }
            }
        }

        let px = point[0] as f32;
        let py = point[1] as f32;
        let mut best: Option<(f32, WallFace)> = None;

        let mut test_quad = |c0: [i32; 2],
                             c1: [i32; 2],
                             normal: [i32; 2],
                             face: WallFace,
                             _seg_tile: [i32; 2],
                             _seg_bit: u8| {
            let quad_h = wall_h;
            let mid = [(c0[0] + c1[0]) / 2, (c0[1] + c1[1]) / 2];
            let p_mid = lot_point(&self.view.camera, &self.lot_shape, [mid[0], mid[1], lvl]);
            let p_out = lot_point(
                &self.view.camera,
                &self.lot_shape,
                [mid[0] + normal[0], mid[1] + normal[1], lvl],
            );
            // Front-facing iff outward normal projects downward toward camera (`delta_y > 0`).
            if p_out[1] <= p_mid[1] {
                return;
            }
            let p0 = lot_point(&self.view.camera, &self.lot_shape, [c0[0], c0[1], lvl]);
            let p1 = lot_point(&self.view.camera, &self.lot_shape, [c1[0], c1[1], lvl]);
            let x0 = (p0[0] + pick::ORIGIN_COLUMN) as f32;
            let y0 = p0[1] as f32;
            let x1 = (p1[0] + pick::ORIGIN_COLUMN) as f32;
            let y1 = p1[1] as f32;
            let min_x = x0.min(x1) - 2.0;
            let max_x = x0.max(x1) + 2.0;
            if px < min_x || px > max_x {
                return;
            }
            let span = (x1 - x0).abs();
            let t = if span < 1.0 {
                0.5
            } else {
                ((px - x0) / (x1 - x0)).clamp(0.0, 1.0)
            };
            let y_bot = y0 + t * (y1 - y0);
            if py >= y_bot - quad_h as f32 - 2.0 && py <= y_bot + 3.0 {
                let score = y_bot;
                if best.is_none_or(|(b, _)| score > b) {
                    best = Some((score, face));
                }
            }
        };

        for (x, y) in candidates {
            let segs = walls[sims_render::Lot::cell(x, y)].segments;
            let fx = (x as i32) * 16;
            let fy = (y as i32) * 16;
            let seg_tile = [x as i32, y as i32];
            if (segs & WALL_WEST) != 0 {
                test_quad(
                    [fx, fy],
                    [fx, fy + 16],
                    [4, 0],
                    WallFace {
                        tile: [x as u8, y as u8],
                        bit: WALL_WEST,
                        side: 0,
                    },
                    seg_tile,
                    WALL_WEST,
                );
                if x > 0 {
                    test_quad(
                        [fx, fy],
                        [fx, fy + 16],
                        [-4, 0],
                        WallFace {
                            tile: [(x - 1) as u8, y as u8],
                            bit: WALL_EAST,
                            side: 0,
                        },
                        seg_tile,
                        WALL_WEST,
                    );
                }
            }
            if (segs & WALL_NORTH) != 0 {
                test_quad(
                    [fx, fy],
                    [fx + 16, fy],
                    [0, 4],
                    WallFace {
                        tile: [x as u8, y as u8],
                        bit: WALL_NORTH,
                        side: 0,
                    },
                    seg_tile,
                    WALL_NORTH,
                );
                if y > 0 {
                    test_quad(
                        [fx, fy],
                        [fx + 16, fy],
                        [0, -4],
                        WallFace {
                            tile: [x as u8, (y - 1) as u8],
                            bit: WALL_SOUTH,
                            side: 0,
                        },
                        seg_tile,
                        WALL_NORTH,
                    );
                }
            }
            if (segs & WALL_DESCENDING) != 0 {
                test_quad(
                    [fx + 16, fy],
                    [fx, fy + 16],
                    [-4, -4],
                    WallFace {
                        tile: [x as u8, y as u8],
                        bit: WALL_DESCENDING,
                        side: 0,
                    },
                    seg_tile,
                    WALL_DESCENDING,
                );
                test_quad(
                    [fx + 16, fy],
                    [fx, fy + 16],
                    [4, 4],
                    WallFace {
                        tile: [x as u8, y as u8],
                        bit: WALL_DESCENDING,
                        side: 1,
                    },
                    seg_tile,
                    WALL_DESCENDING,
                );
            }
            if (segs & WALL_ASCENDING) != 0 {
                test_quad(
                    [fx, fy],
                    [fx + 16, fy + 16],
                    [-4, 4],
                    WallFace {
                        tile: [x as u8, y as u8],
                        bit: WALL_ASCENDING,
                        side: 0,
                    },
                    seg_tile,
                    WALL_ASCENDING,
                );
                test_quad(
                    [fx, fy],
                    [fx + 16, fy + 16],
                    [4, -4],
                    WallFace {
                        tile: [x as u8, y as u8],
                        bit: WALL_ASCENDING,
                        side: 1,
                    },
                    seg_tile,
                    WALL_ASCENDING,
                );
            }
        }
        best.map(|(_, f)| f)
    }

    pub(super) fn hover_build(&mut self, point: [i32; 2]) -> bool {
        if self.stopped.is_some() {
            return false;
        }
        let level = u8::try_from(self.view.camera.level)
            .unwrap_or(1)
            .clamp(1, 2);
        let active = self.lot_shape.size;
        let tool = self.hud.build_state.tool;

        // 1. Update active drag if one is in progress.
        if let Some(mut drag) = self.build_drag.take() {
            let prices = self.hud.build_prices(&self.assets);
            let tool_prices = self.hud.tool_prices(&self.assets);
            match &mut drag {
                BuildDrag::Wall {
                    start_corner,
                    end_corner,
                    style,
                    mode,
                    plan,
                } => {
                    self.terrain_hover_overlay = None;
                    self.water_hover_overlay = None;
                    let fine = self.unproject_build_fine(point);
                    let corner =
                        sims_vm::snap_wall_corner_turned(fine, active, self.wall_snap_rotation());
                    *end_corner = corner;
                    *mode = self.current_wall_drag_mode();
                    if !self.coop.is_active()
                        && let Some(mut cur) = self.wall_cursor.take()
                    {
                        let cfine = sims_vm::wall_cursor_fine(corner, level);
                        let _ = self.lot.build_cursor_move(
                            &mut cur,
                            cfine,
                            Some(0),
                            Some(mode.cursor_mode()),
                        );
                        self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
                        self.wall_cursor = Some(cur);
                    }
                    // The lot's planner: with its definitions, so a sold
                    // door's or window's tile with no wall style keeps its
                    // wall in the preview and the price (`0x463564`); in
                    // rotation 0 while co-op is attached, as the peers plan
                    // their wall edits; and with the placement bypass
                    // (`0x4887a4`, `0x43544c`), which co-op masks off.
                    let computed = self.lot.plan_wall_drag(
                        [*start_corner, *end_corner],
                        level,
                        *style,
                        *mode,
                        &prices,
                    );
                    if computed.valid {
                        let mut preview_world = self.lot.world().clone();
                        sims_vm::preview_wall_on_world(&mut preview_world, &computed);
                        self.build_preview_shape = sims_render::Lot::from_world(&preview_world)
                            .ok()
                            .map(|s| s.with_floor_rotation(self.lot.floor_rotation()));
                    } else {
                        self.build_preview_shape = None;
                    }
                    *plan = Some(computed);
                }
                BuildDrag::Floor {
                    start_tile,
                    end_tile,
                    floor_id,
                    mode,
                    split_half,
                    plan,
                } => {
                    self.terrain_hover_overlay = None;
                    self.water_hover_overlay = None;
                    let fine = self.unproject_build_fine(point);
                    let tile = [fine[0] >> 4, fine[1] >> 4];
                    *end_tile = tile;
                    *mode = self.current_floor_drag_mode();
                    *split_half = self.split_half_at(fine, tile[0], tile[1], level);
                    let computed = self.lot.plan_floor_edit(
                        *start_tile,
                        *end_tile,
                        level,
                        *floor_id,
                        *mode,
                        &prices,
                        *split_half,
                    );
                    if computed.valid {
                        let mut preview_world = self.lot.world().clone();
                        sims_vm::preview_floor_on_world(&mut preview_world, &computed);
                        self.build_preview_shape = sims_render::Lot::from_world(&preview_world)
                            .ok()
                            .map(|s| s.with_floor_rotation(self.lot.floor_rotation()));
                    } else {
                        self.build_preview_shape = None;
                    }
                    *plan = Some(computed);
                }
                BuildDrag::Wallpaper {
                    faces,
                    pattern_id,
                    mode,
                    plan,
                } => {
                    self.terrain_hover_overlay = None;
                    self.water_hover_overlay = None;
                    *mode = self.current_wallpaper_drag_mode();
                    if let Some(face) = self.pick_wall_face(point) {
                        if !self.coop.is_active()
                            && let Some(mut cur) = self.wall_cursor.take()
                        {
                            let cfine = sims_vm::wallpaper_cursor_fine(face, level);
                            let facing =
                                sims_vm::wallpaper_cursor_facing(face, self.view.camera.rotation);
                            let _ = self.lot.build_cursor_move(&mut cur, cfine, facing, Some(2));
                            self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
                            self.wall_cursor = Some(cur);
                        }
                        if !faces.contains(&face) {
                            faces.push(face);
                        }
                    }
                    let computed =
                        self.lot
                            .plan_wallpaper_edit(faces, level, *pattern_id, *mode, &prices);
                    if computed.valid {
                        let mut preview_world = self.lot.world().clone();
                        sims_vm::preview_wallpaper_on_world(&mut preview_world, &computed);
                        self.build_preview_shape = sims_render::Lot::from_world(&preview_world)
                            .ok()
                            .map(|s| s.with_floor_rotation(self.lot.floor_rotation()));
                    } else {
                        self.build_preview_shape = None;
                    }
                    *plan = Some(computed);
                }
                BuildDrag::Terrain {
                    start,
                    end,
                    mode,
                    plan,
                } => {
                    self.water_hover_overlay = None;
                    self.build_preview_shape = None;
                    if level > 1 {
                        self.terrain_hover_overlay = None;
                        return true;
                    }
                    *mode = self.current_terrain_mode();
                    let fine = self.unproject_build_fine(point);
                    *end = terrain_coord_for_mode(fine, active, *mode);
                    let computed = self
                        .lot
                        .plan_terrain_edit(*start, *end, *mode, &tool_prices);
                    self.terrain_hover_overlay =
                        Some(terrain_overlay_for_drag(*start, *end, *mode));
                    *plan = Some(computed);
                }
                BuildDrag::Water {
                    start_tile,
                    end_tile,
                    mode,
                    plan,
                } => {
                    self.terrain_hover_overlay = None;
                    self.build_preview_shape = None;
                    if level > 1 {
                        self.water_hover_overlay = None;
                        return true;
                    }
                    // 1.91's Ctrl handlers (`0x497f53`, `0x497f72`) switch
                    // the Water mode (`+0x2c`) only while no drag is held
                    // (`+0x30`, set at the release `0x497e52`), so a drag
                    // keeps its press's mode, and the reference its press
                    // recorded (`+0x44`).
                    let fine = self.unproject_build_fine(point);
                    let tile = [fine[0] >> 4, fine[1] >> 4];
                    *end_tile = tile;
                    let computed = match plan {
                        Some(press) => self.lot.plan_water_drag(
                            press.reference,
                            *start_tile,
                            *end_tile,
                            *mode,
                            &tool_prices,
                        ),
                        None => {
                            self.lot
                                .plan_water_edit(*start_tile, *end_tile, *mode, &tool_prices)
                        }
                    };
                    self.water_hover_overlay = Some(WaterOverlay {
                        tool: RenderWaterTool::Pond,
                        action: if *mode == WaterMode::Remove {
                            WaterAction::Remove
                        } else {
                            WaterAction::Dig
                        },
                        start: *start_tile,
                        end: *end_tile,
                    });
                    *plan = Some(computed);
                }
                BuildDrag::Pool {
                    start_tile,
                    end_tile,
                    mode,
                    plan,
                } => {
                    self.terrain_hover_overlay = None;
                    self.build_preview_shape = None;
                    if level > 1 {
                        self.water_hover_overlay = None;
                        return true;
                    }
                    *mode = self.current_pool_mode();
                    let fine = self.unproject_build_fine(point);
                    let tile = [fine[0] >> 4, fine[1] >> 4];
                    *end_tile = tile;
                    let computed =
                        self.lot
                            .plan_pool_edit(*start_tile, *end_tile, *mode, &tool_prices);
                    self.water_hover_overlay = Some(WaterOverlay {
                        tool: RenderWaterTool::Pool,
                        action: if *mode == PoolMode::Demolish {
                            WaterAction::Remove
                        } else {
                            WaterAction::Dig
                        },
                        start: *start_tile,
                        end: *end_tile,
                    });
                    *plan = Some(computed);
                }
            }
            self.build_drag = Some(drag);
            return true;
        }

        // 2. Non-dragging hover: move `"Wall Cursor"`, Terrain/Water overlays, and Shift room-fills.
        self.build_preview_shape = None;
        self.terrain_hover_overlay = None;
        self.water_hover_overlay = None;
        match tool {
            Some(BuildTool::Wall) => {
                let fine = self.unproject_build_fine(point);
                let corner =
                    sims_vm::snap_wall_corner_turned(fine, active, self.wall_snap_rotation());
                let mode = self.current_wall_drag_mode().cursor_mode();
                if !self.coop.is_active()
                    && let Some(mut cur) = self.wall_cursor.take()
                {
                    let cfine = sims_vm::wall_cursor_fine(corner, level);
                    let _ = self
                        .lot
                        .build_cursor_move(&mut cur, cfine, Some(0), Some(mode));
                    self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
                    self.wall_cursor = Some(cur);
                }
                true
            }
            Some(BuildTool::Wallpaper) => {
                if let Some(face) = self.pick_wall_face(point) {
                    if !self.coop.is_active()
                        && let Some(mut cur) = self.wall_cursor.take()
                    {
                        let cfine = sims_vm::wallpaper_cursor_fine(face, level);
                        let facing =
                            sims_vm::wallpaper_cursor_facing(face, self.view.camera.rotation);
                        let _ = self.lot.build_cursor_move(&mut cur, cfine, facing, Some(2));
                        self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
                        self.wall_cursor = Some(cur);
                    }
                    if self.shift_held {
                        let pat = self.hud.build_state.last_wallpaper.unwrap_or(1);
                        let prices = self.hud.build_prices(&self.assets);
                        let mode = self.current_wallpaper_drag_mode();
                        let plan = self
                            .lot
                            .plan_wallpaper_edit(&[face], level, pat, mode, &prices);
                        if plan.valid {
                            let mut preview_world = self.lot.world().clone();
                            sims_vm::preview_wallpaper_on_world(&mut preview_world, &plan);
                            self.build_preview_shape = sims_render::Lot::from_world(&preview_world)
                                .ok()
                                .map(|s| s.with_floor_rotation(self.lot.floor_rotation()));
                        }
                    }
                    true
                } else {
                    self.hide_build_cursor()
                }
            }
            Some(BuildTool::Floor) if self.shift_held => {
                let fine = self.unproject_build_fine(point);
                let tile = [fine[0] >> 4, fine[1] >> 4];
                let split_half = self.split_half_at(fine, tile[0], tile[1], level);
                let fid = self.hud.build_state.last_floor.unwrap_or(1);
                let prices = self.hud.build_prices(&self.assets);
                let mode = self.current_floor_drag_mode();
                let plan = self
                    .lot
                    .plan_floor_edit(tile, tile, level, fid, mode, &prices, split_half);
                if plan.valid {
                    let mut preview_world = self.lot.world().clone();
                    sims_vm::preview_floor_on_world(&mut preview_world, &plan);
                    self.build_preview_shape = sims_render::Lot::from_world(&preview_world)
                        .ok()
                        .map(|s| s.with_floor_rotation(self.lot.floor_rotation()));
                    return true;
                }
                false
            }
            Some(BuildTool::Terrain) if level == 1 => {
                let mode = self.current_terrain_mode();
                let fine = self.unproject_build_fine(point);
                let coord = terrain_coord_for_mode(fine, active, mode);
                self.terrain_hover_overlay = Some(terrain_overlay_for_drag(coord, coord, mode));
                true
            }
            Some(BuildTool::Water) if level == 1 => {
                let fine = self.unproject_build_fine(point);
                let tile = [fine[0] >> 4, fine[1] >> 4];
                let (wtool, action) = match self.hud.build_state.water_subtool {
                    WaterSubtool::Pool => (
                        RenderWaterTool::Pool,
                        if self.ctrl_held {
                            WaterAction::Remove
                        } else {
                            WaterAction::Dig
                        },
                    ),
                    WaterSubtool::Water => (
                        RenderWaterTool::Pond,
                        if self.ctrl_held {
                            WaterAction::Remove
                        } else {
                            WaterAction::Dig
                        },
                    ),
                };
                self.water_hover_overlay = Some(WaterOverlay {
                    tool: wtool,
                    action,
                    start: tile,
                    end: tile,
                });
                true
            }
            _ => false,
        }
    }

    pub(super) fn hide_build_cursor(&mut self) -> bool {
        let had_overlay = self.build_preview_shape.take().is_some()
            || self.terrain_hover_overlay.take().is_some()
            || self.water_hover_overlay.take().is_some();
        if self.coop.is_active() {
            self.wall_cursor = None;
            return had_overlay;
        }
        let Some(mut cur) = self.wall_cursor.take() else {
            return had_overlay;
        };
        let was_on_lot = cur.position[0] >= 0;
        if was_on_lot {
            let _ = self.lot.build_cursor_hide(&mut cur);
            self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
        }
        self.wall_cursor = Some(cur);
        was_on_lot || had_overlay
    }

    /// The 1.91 terrain tool the Terrain subtool stands for, whose
    /// limiter its refusals go through.
    fn terrain_sound_tool(&self) -> Tool {
        match self.hud.build_state.terrain_subtool {
            TerrainSubtool::Raise => Tool::Raise,
            TerrainSubtool::Lower => Tool::Lower,
            TerrainSubtool::Level => Tool::Level,
            TerrainSubtool::Grass => Tool::Grass,
        }
    }

    /// The 1.91 tool whose limiter `drag`'s sounds go through.
    fn drag_sound_tool(&self, drag: &BuildDrag) -> Tool {
        match drag {
            BuildDrag::Wall { .. } => Tool::Wall,
            BuildDrag::Floor { .. } => Tool::Floor,
            BuildDrag::Wallpaper { .. } => Tool::Wallpaper,
            BuildDrag::Terrain { .. } => self.terrain_sound_tool(),
            BuildDrag::Water { .. } => Tool::Water,
            BuildDrag::Pool { .. } => Tool::Pool,
        }
    }

    /// A Pool or Water removal's limited sound: `UI_buy_moneyback` when
    /// it refunds (`net_cost < 0`), `UI_archtool_delete` when not
    /// (`0x48f3d3..0x48f427`, `0x497acf`/`0x497ad9`).
    fn play_removal(&mut self, tool: Tool, net_cost: i32) {
        let sound = if net_cost < 0 {
            Limited::BuyMoneyback
        } else {
            Limited::Delete
        };
        self.play_limited(tool, sound);
    }

    pub(super) fn press_build(&mut self, point: [i32; 2]) -> Outcome {
        if self.lot.has_active_emergency() {
            self.hud.play(crate::hud::ERROR);
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
            return Outcome::redraw();
        }
        let level = u8::try_from(self.view.camera.level)
            .unwrap_or(1)
            .clamp(1, 2);
        let active = self.lot_shape.size;
        self.pointer = Some(point);
        match self.hud.build_state.tool {
            Some(BuildTool::Wall) => {
                let fine = self.unproject_build_fine(point);
                if !wall_press_open(self.lot.world(), fine, self.lot.placement_bypass()) {
                    self.play_limited(Tool::Wall, Limited::Error);
                    let sounds = self.hud.take_sounds();
                    self.keep_sounds(sounds);
                    return Outcome::redraw();
                }
                let corner =
                    sims_vm::snap_wall_corner_turned(fine, active, self.wall_snap_rotation());
                let style = WallStyle::from_style_id(self.hud.build_state.last_wall_style)
                    .unwrap_or(WallStyle::Standard);
                let mode = self.current_wall_drag_mode();
                // `0x48b1d3..0x48b22d`, `0x48b055..0x48b146`: upstairs a
                // build (any mode but 1, Control without Shift) needs an
                // open, supported tile around the corner. None is message
                // `0x20` and the limited `UI_error`; a closed own tile with
                // support ends the press silently. Co-op asks it too, in
                // the rotation its peers plan wall edits in (0, as the
                // preview above) and without the host's Move Objects.
                let press = if self.coop.is_active() {
                    sims_vm::wall_press_at(
                        self.lot.world(),
                        corner,
                        level,
                        0,
                        mode == WallDragMode::Demolish,
                        false,
                    )
                } else {
                    self.lot
                        .wall_press(corner, level, mode == WallDragMode::Demolish)
                };
                match press {
                    sims_vm::WallPress::Drag => {}
                    sims_vm::WallPress::Unsupported => {
                        self.play_limited(Tool::Wall, Limited::Error);
                        let sounds = self.hud.take_sounds();
                        self.keep_sounds(sounds);
                        return Outcome::redraw();
                    }
                    sims_vm::WallPress::Ignored => return Outcome::redraw(),
                }
                if !self.coop.is_active()
                    && let Some(mut cur) = self.wall_cursor.take()
                {
                    let cfine = sims_vm::wall_cursor_fine(corner, level);
                    let _ = self.lot.build_cursor_move(
                        &mut cur,
                        cfine,
                        Some(0),
                        Some(mode.cursor_mode()),
                    );
                    self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
                    self.wall_cursor = Some(cur);
                }
                self.build_drag = Some(BuildDrag::Wall {
                    start_corner: corner,
                    end_corner: corner,
                    style,
                    mode,
                    plan: None,
                });
                // `0x48b1a4..0x48b1cc`: the press plays the drag tool's
                // press unless the mode is 1 (Control without Shift); a
                // Shift+Control room-box demolition (mode 2) plays it.
                if mode != WallDragMode::Demolish {
                    self.hud.play(crate::hud::BLD_DRAG_DOWN);
                }
                let sounds = self.hud.take_sounds();
                self.keep_sounds(sounds);
                Outcome::redraw()
            }
            Some(BuildTool::Floor) => {
                let fine = self.unproject_build_fine(point);
                let tile = [fine[0] >> 4, fine[1] >> 4];
                let split_half = self.split_half_at(fine, tile[0], tile[1], level);
                let floor_id = self
                    .hud
                    .build_state
                    .last_floor
                    .or_else(|| self.hud.ensure_build_catalog(&self.assets).default_floor())
                    .unwrap_or(1);
                let mode = self.current_floor_drag_mode();
                let prices = self.hud.build_prices(&self.assets);
                let plan = self
                    .lot
                    .plan_floor_edit(tile, tile, level, floor_id, mode, &prices, split_half);
                if plan.valid {
                    let mut preview_world = self.lot.world().clone();
                    sims_vm::preview_floor_on_world(&mut preview_world, &plan);
                    self.build_preview_shape = sims_render::Lot::from_world(&preview_world)
                        .ok()
                        .map(|s| s.with_floor_rotation(self.lot.floor_rotation()));
                }
                // `0x488850..0x48888e`: removing (modes 1 and 3) is silent
                // at the press; otherwise a press that lays floor plays the
                // drag tool's press, and one that cannot the limited
                // `UI_error`.
                let lays = plan.valid && plan.affordable;
                self.build_drag = Some(BuildDrag::Floor {
                    start_tile: tile,
                    end_tile: tile,
                    floor_id,
                    mode,
                    split_half,
                    plan: Some(plan),
                });
                if !mode.is_remove() {
                    if lays {
                        self.hud.play(crate::hud::BLD_DRAG_DOWN);
                    } else {
                        self.play_limited(Tool::Floor, Limited::Error);
                    }
                }
                let sounds = self.hud.take_sounds();
                self.keep_sounds(sounds);
                Outcome::redraw()
            }
            Some(BuildTool::Wallpaper) => {
                let Some(face) = self.pick_wall_face(point) else {
                    // Stripping is silent at the press, as it is with a
                    // face (`0x48a239..0x48a27c`).
                    if matches!(
                        self.current_wallpaper_drag_mode(),
                        WallpaperDragMode::Apply | WallpaperDragMode::RoomFillApply
                    ) {
                        self.play_limited(Tool::Wallpaper, Limited::Error);
                    }
                    let sounds = self.hud.take_sounds();
                    self.keep_sounds(sounds);
                    return Outcome::redraw();
                };
                if !self.coop.is_active()
                    && let Some(mut cur) = self.wall_cursor.take()
                {
                    let cfine = sims_vm::wallpaper_cursor_fine(face, level);
                    let facing = sims_vm::wallpaper_cursor_facing(face, self.view.camera.rotation);
                    let _ = self.lot.build_cursor_move(&mut cur, cfine, facing, Some(2));
                    self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
                    self.wall_cursor = Some(cur);
                }
                let pattern_id = self
                    .hud
                    .build_state
                    .last_wallpaper
                    .or_else(|| {
                        self.hud
                            .ensure_build_catalog(&self.assets)
                            .default_wallpaper()
                    })
                    .unwrap_or(1);
                let mode = self.current_wallpaper_drag_mode();
                let prices = self.hud.build_prices(&self.assets);
                let plan = self
                    .lot
                    .plan_wallpaper_edit(&[face], level, pattern_id, mode, &prices);
                if plan.valid {
                    let mut preview_world = self.lot.world().clone();
                    sims_vm::preview_wallpaper_on_world(&mut preview_world, &plan);
                    self.build_preview_shape = sims_render::Lot::from_world(&preview_world)
                        .ok()
                        .map(|s| s.with_floor_rotation(self.lot.floor_rotation()));
                }
                // `0x48a239..0x48a27c`: as Floor, stripping (modes 1 and 3)
                // for removing.
                let papers = plan.valid && plan.affordable;
                self.build_drag = Some(BuildDrag::Wallpaper {
                    faces: vec![face],
                    pattern_id,
                    mode,
                    plan: Some(plan),
                });
                if !mode.is_strip() {
                    if papers {
                        self.hud.play(crate::hud::BLD_DRAG_DOWN);
                    } else {
                        self.play_limited(Tool::Wallpaper, Limited::Error);
                    }
                }
                let sounds = self.hud.take_sounds();
                self.keep_sounds(sounds);
                Outcome::redraw()
            }
            Some(BuildTool::Terrain) => {
                // Native `cDirtTool::OnMouseDown` (`0x490a5c..0x490a9b`): ground
                // terrain tools refuse on upper floors (`level > 1`) with an error cue.
                if level > 1 {
                    self.play_limited(self.terrain_sound_tool(), Limited::Error);
                    let sounds = self.hud.take_sounds();
                    self.keep_sounds(sounds);
                    return Outcome::redraw();
                }
                let mode = self.current_terrain_mode();
                let fine = self.unproject_build_fine(point);
                let coord = terrain_coord_for_mode(fine, active, mode);
                let tool_prices = self.hud.tool_prices(&self.assets);
                let plan = self.lot.plan_terrain_edit(coord, coord, mode, &tool_prices);
                self.terrain_hover_overlay = Some(terrain_overlay_for_drag(coord, coord, mode));
                // The terrain tools have no drag tool sound.
                self.build_drag = Some(BuildDrag::Terrain {
                    start: coord,
                    end: coord,
                    mode,
                    plan: Some(plan),
                });
                Outcome::redraw()
            }
            Some(BuildTool::Water) => {
                // Native `cPoolTool::OnMouseDown` (`0x48f00d`) and
                // `cWaterTool::OnMouseDown` (`0x497786`): refuse on
                // `level > 1`, with message `0x1f` (`0x4863ba`) and no
                // sound (`0x48f017..0x48f28f`, `0x497790..0x497a08`).
                if level > 1 {
                    return Outcome::redraw();
                }
                let tool = match self.hud.build_state.water_subtool {
                    WaterSubtool::Pool => Tool::Pool,
                    WaterSubtool::Water => Tool::Water,
                };
                let fine = self.unproject_build_fine(point);
                let tile = [fine[0] >> 4, fine[1] >> 4];
                let tool_prices = self.hud.tool_prices(&self.assets);
                // The press's tile and its `+[1, 1]` corner both inside the
                // lot's inner edge (`1..=size-2`, as the plans bound it).
                let edge = i32::from(self.lot.world().size) - 2;
                let in_lot = tile.iter().all(|&t| (1..edge).contains(&t));
                let press = match self.hud.build_state.water_subtool {
                    WaterSubtool::Pool => {
                        let mode = self.current_pool_mode();
                        let plan = self.lot.plan_pool_edit(tile, tile, mode, &tool_prices);
                        let press = water_press(
                            in_lot,
                            mode == PoolMode::Demolish,
                            self.lot.pool_drag_refused(tile, tile, mode),
                            plan.affordable,
                            !plan.pool_changes.is_empty(),
                        );
                        self.water_hover_overlay = Some(WaterOverlay {
                            tool: RenderWaterTool::Pool,
                            action: if mode == PoolMode::Demolish {
                                WaterAction::Remove
                            } else {
                                WaterAction::Dig
                            },
                            start: tile,
                            end: tile,
                        });
                        self.build_drag = Some(BuildDrag::Pool {
                            start_tile: tile,
                            end_tile: tile,
                            mode,
                            plan: Some(plan),
                        });
                        press
                    }
                    WaterSubtool::Water => {
                        let mode = self.current_water_mode();
                        let plan = self.lot.plan_water_edit(tile, tile, mode, &tool_prices);
                        let press = water_press(
                            in_lot,
                            mode == WaterMode::Remove,
                            self.lot.water_drag_refused(tile, tile, mode),
                            plan.affordable,
                            !plan.water_changes.is_empty(),
                        );
                        self.water_hover_overlay = Some(WaterOverlay {
                            tool: RenderWaterTool::Pond,
                            action: if mode == WaterMode::Remove {
                                WaterAction::Remove
                            } else {
                                WaterAction::Dig
                            },
                            start: tile,
                            end: tile,
                        });
                        self.build_drag = Some(BuildDrag::Water {
                            start_tile: tile,
                            end_tile: tile,
                            mode,
                            plan: Some(plan),
                        });
                        press
                    }
                };
                // An off-lot or refused press returns before the drag
                // starts (`0x48f286`, `0x48f17a`, `0x48f190` → `0x48f296`;
                // Water `0x4979ff`, `0x4978f3`, `0x497909` → `0x497a0f`): no
                // drag object (`+0x34`), so the release has nothing to
                // commit.
                if !press.drags() {
                    self.build_drag = None;
                }
                match press {
                    WaterPress::Drag => self.hud.play(crate::hud::BLD_DRAG_DOWN),
                    WaterPress::Refused => self.play_limited(tool, Limited::Error),
                    WaterPress::Quiet | WaterPress::Stopped => {}
                }
                let sounds = self.hud.take_sounds();
                self.keep_sounds(sounds);
                Outcome::redraw()
            }
            _ => Outcome::default(),
        }
    }

    pub(super) fn release_build(&mut self, point: [i32; 2]) -> Outcome {
        if self.hud.covers(point) {
            self.build_drag = None;
            self.build_preview_shape = None;
            self.terrain_hover_overlay = None;
            self.water_hover_overlay = None;
            self.hide_build_cursor();
            return Outcome::redraw();
        }
        self.pointer = Some(point);
        self.hover_build(point);
        let Some(drag) = self.build_drag.take() else {
            return Outcome::default();
        };
        self.build_preview_shape = None;
        self.terrain_hover_overlay = None;
        self.water_hover_overlay = None;
        if self.coop.is_active() {
            return self.commit_build_coop(drag);
        }
        let tool = self.drag_sound_tool(&drag);
        match drag {
            // Wall (`0x48b563..0x48b592`): a demolition plays only the
            // limited `UI_archtool_delete`, whatever it refunds; a build
            // plays the drag tool's release.
            BuildDrag::Wall {
                start_corner,
                end_corner,
                mode,
                plan,
                ..
            } => {
                if let Some(plan) = plan {
                    if plan.valid && plan.affordable {
                        match self.lot.build_commit_wall(&plan) {
                            Ok(true) => {
                                self.dirty = true;
                                if mode.is_demolish() {
                                    self.play_limited(tool, Limited::Delete);
                                } else {
                                    self.hud.play(crate::hud::BLD_DRAG_UP);
                                }
                            }
                            Ok(false) => self.play_limited(tool, Limited::Error),
                            Err(e) => {
                                self.note = Some(format!("Wall edit failed: {e}"));
                                self.play_limited(tool, Limited::Error);
                            }
                        }
                    } else if start_corner != end_corner {
                        self.play_limited(tool, Limited::Error);
                    }
                }
            }
            // Floor (`0x488a8a..0x488aed`): laying plays the drag tool's
            // release; a room fill (mode 2) plays nothing; removing
            // (modes 1 and 3) plays the limited `UI_archtool_delete`.
            BuildDrag::Floor { mode, plan, .. } => {
                if let Some(plan) = plan {
                    if plan.valid && plan.affordable {
                        match self.lot.build_commit_floor(&plan) {
                            Ok(true) => {
                                self.dirty = true;
                                match mode {
                                    FloorDragMode::Lay => self.hud.play(crate::hud::BLD_DRAG_UP),
                                    FloorDragMode::RoomFillLay => {}
                                    FloorDragMode::Remove | FloorDragMode::RoomFillRemove => {
                                        self.play_limited(tool, Limited::Delete);
                                    }
                                }
                            }
                            Ok(false) => self.play_limited(tool, Limited::Error),
                            Err(e) => {
                                self.note = Some(format!("Floor edit failed: {e}"));
                                self.play_limited(tool, Limited::Error);
                            }
                        }
                    } else if !plan.affordable {
                        self.play_limited(tool, Limited::Error);
                    }
                }
            }
            // Wallpaper (`0x48a3a9..0x48a41d`, `0x48a566..0x48a59a`): as
            // Floor, stripping (modes 1 and 3) for removing.
            BuildDrag::Wallpaper { mode, plan, .. } => {
                if let Some(plan) = plan {
                    if plan.valid && plan.affordable {
                        match self.lot.build_commit_wallpaper(&plan) {
                            Ok(true) => {
                                self.dirty = true;
                                match mode {
                                    WallpaperDragMode::Apply => {
                                        self.hud.play(crate::hud::BLD_DRAG_UP);
                                    }
                                    WallpaperDragMode::RoomFillApply => {}
                                    WallpaperDragMode::Strip | WallpaperDragMode::RoomFillStrip => {
                                        self.play_limited(tool, Limited::Delete);
                                    }
                                }
                            }
                            Ok(false) => self.play_limited(tool, Limited::Error),
                            Err(e) => {
                                self.note = Some(format!("Wallpaper edit failed: {e}"));
                                self.play_limited(tool, Limited::Error);
                            }
                        }
                    } else if !plan.affordable {
                        self.play_limited(tool, Limited::Error);
                    }
                }
            }
            // The terrain tools play no drag tool sound. B2: the Level
            // tool's commit plays `Ui_terrain_level` (`0x485050`); B3: a
            // Raise or Lower step plays `Ui_terrain_raise` or
            // `Ui_terrain_lower` by the way it went (`0x491f63..0x491f80`).
            // Neither is limited. The grass tool has only its limited
            // `UI_error`.
            BuildDrag::Terrain { mode, plan, .. } => {
                if let Some(plan) = plan {
                    if plan.valid && plan.affordable {
                        match self.lot.build_commit_terrain(&plan) {
                            Ok(true) => {
                                self.view.camera.focus.masks_built_at = None;
                                self.dirty = true;
                                if let Some(sound) = terrain_sound(mode) {
                                    self.hud.play(sound);
                                }
                            }
                            Ok(false) => self.play_limited(tool, Limited::Error),
                            Err(e) => {
                                self.note = Some(format!("Terrain edit failed: {e}"));
                                self.play_limited(tool, Limited::Error);
                            }
                        }
                    } else if !plan.affordable || terrain_sound(mode).is_some() {
                        // A Raise, Lower or Level step that changes nothing
                        // (blocked by a wall or the slope) errs too
                        // (`0x491fd4`, `0x48509b`).
                        self.play_limited(tool, Limited::Error);
                    }
                }
            }
            // Water (`0x497aab..0x497ad9`) and Pool (`0x48f340..0x48f362`):
            // a removal that refunds plays the limited `UI_buy_moneyback`,
            // one that does not the limited `UI_archtool_delete`.
            BuildDrag::Water { mode, plan, .. } => {
                if let Some(plan) = plan {
                    if plan.valid && plan.affordable {
                        match self.lot.build_commit_water(&plan) {
                            Ok(true) => {
                                self.dirty = true;
                                if mode == WaterMode::Remove {
                                    self.play_removal(tool, plan.net_cost);
                                } else {
                                    self.hud.play(crate::hud::BLD_DRAG_UP);
                                }
                            }
                            Ok(false) => self.play_limited(tool, Limited::Error),
                            Err(e) => {
                                self.note = Some(format!("Water edit failed: {e}"));
                                self.play_limited(tool, Limited::Error);
                            }
                        }
                    } else if !plan.affordable {
                        self.play_limited(tool, Limited::Error);
                    }
                }
            }
            BuildDrag::Pool { mode, plan, .. } => {
                if let Some(plan) = plan {
                    if plan.valid && plan.affordable {
                        match self.lot.build_commit_pool(&plan) {
                            Ok(true) => {
                                self.dirty = true;
                                if mode == PoolMode::Demolish {
                                    self.play_removal(tool, plan.net_cost);
                                } else {
                                    self.hud.play(crate::hud::BLD_DRAG_UP);
                                }
                            }
                            Ok(false) => self.play_limited(tool, Limited::Error),
                            Err(e) => {
                                self.note = Some(format!("Pool edit failed: {e}"));
                                self.play_limited(tool, Limited::Error);
                            }
                        }
                    } else if !plan.affordable {
                        self.play_limited(tool, Limited::Error);
                    }
                }
            }
        }
        self.refresh_world();
        self.layout_build();
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        Outcome::redraw()
    }

    /// Draws the floating Architecture cost/refund tag next to the cursor while
    /// dragging a wall, floor, wallpaper, terrain, water, or pool edit.
    pub(super) fn draw_build_cost_label(&mut self) {
        let Some([px, py]) = self.pointer else {
            return;
        };
        let (cost, affordable) = match &self.build_drag {
            Some(BuildDrag::Wall { plan: Some(p), .. }) if p.valid => (p.net_cost, p.affordable),
            Some(BuildDrag::Floor { plan: Some(p), .. }) if p.valid => (p.net_cost, p.affordable),
            Some(BuildDrag::Wallpaper { plan: Some(p), .. }) if p.valid => {
                (p.net_cost, p.affordable)
            }
            Some(BuildDrag::Terrain { plan: Some(p), .. }) if p.valid => (p.net_cost, p.affordable),
            Some(BuildDrag::Water { plan: Some(p), .. }) if p.valid => (p.net_cost, p.affordable),
            Some(BuildDrag::Pool { plan: Some(p), .. }) if p.valid => (p.net_cost, p.affordable),
            _ => return,
        };
        if cost == 0 {
            return;
        }
        let Some(font) = self.hud.art.font(10) else {
            return;
        };
        let label = if cost > 0 {
            format!("${cost}")
        } else {
            format!("+${}", -cost)
        };
        let (w, h) = (
            u32::try_from(self.canvas.width).unwrap_or(0),
            u32::try_from(self.canvas.height).unwrap_or(0),
        );
        let Ok(mut frame) =
            sims_ui::frame::Frame::from_packed(w, h, std::mem::take(&mut self.canvas.color))
        else {
            return;
        };
        let text_w = font.width(&label).max(20);
        let box_w = text_w + 10;
        let box_h = font.line_height + 6;
        let bx = (px + 14).clamp(4, (w as i32 - box_w - 4).max(4));
        let by = (py - box_h - 6).clamp(4, (h as i32 - box_h - 4).max(4));
        let bg = if affordable {
            [20, 32, 92]
        } else {
            [110, 24, 24]
        };
        let fg = if cost < 0 {
            [152, 240, 168]
        } else if affordable {
            [248, 240, 180]
        } else {
            [255, 160, 160]
        };
        frame.fill(sims_ui::frame::Rect::new(bx, by, box_w, box_h), bg);
        font.draw(&mut frame, &label, [bx + 5, by + 3], fg);
        self.canvas.color = frame.into_packed();
    }

    /// Refreshes the cached render lot shape and people from `self.lot.world()`.
    pub(super) fn refresh_world(&mut self) {
        self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
        let world = self.lot.world();
        if !self.open_pack_mode {
            self.people.refresh(world);
        }
        match sims_render::Lot::from_world(world) {
            Ok(shape) => self.set_lot_shape(shape.with_floor_rotation(self.lot.floor_rotation())),
            Err(e) => self
                .people
                .note(vec![format!("the lot is not redrawn: {e}")]),
        }
    }
}

/// What a committed terrain edit in `mode` plays (B2, B3): Level's
/// `Ui_terrain_level` (`0x485050`), a Raise or Lower step's
/// `Ui_terrain_raise` or `Ui_terrain_lower` by the way the ground went
/// (`0x491f63..0x491f80`), and nothing for grass.
pub(super) fn terrain_sound(mode: TerrainMode) -> Option<&'static str> {
    match mode {
        TerrainMode::Raise => Some(crate::hud::TERRAIN_RAISE),
        TerrainMode::Lower => Some(crate::hud::TERRAIN_LOWER),
        TerrainMode::Level | TerrainMode::LevelAverage => Some(crate::hud::TERRAIN_LEVEL),
        TerrainMode::RestoreGrass | TerrainMode::RemoveGrass => None,
    }
}

/// Whether the Wall press may start at lot point `fine`
/// (`0x48af8b..0x48afc4`), before it snaps to a corner. Its tile must be
/// inside the lot's inner edge (`0x484a6e`: `[world + 0x70] + 1 ..=
/// [world + 0x74] - 1`, and `+0x78`/`+0x7c` the other way) and not locked
/// (`0x4887a4`: `Arry 8` without `0x20`; the placement bypass `0x6e4ad4`
/// skips the lock, `0x4887bc`). `bypass` is [`sims_vm::boot::Lot::placement_bypass`]:
/// the port's `move_objects`, masked off while co-op is attached, since
/// peers never share one player's cheat. Otherwise the
/// press shows message 1 (`0x48b210`), plays the tool's limited `UI_error`
/// (`0x48b228`) and starts no drag. [`sims_vm::is_buildable_tile`] on
/// level 2 is the bounds and the lock, without the ground floor's road
/// test, which `0x4887a4` does not make.
fn wall_press_open(world: &sims_sim::World, fine: [i32; 2], bypass: bool) -> bool {
    let [x, y] = fine.map(|n| usize::try_from(n >> 4).ok());
    let (Some(x), Some(y)) = (x, y) else {
        return false;
    };
    let size = usize::try_from(world.size).unwrap_or(0);
    let inside =
        (1..size.saturating_sub(1)).contains(&x) && (1..size.saturating_sub(1)).contains(&y);
    inside && (bypass || sims_vm::is_buildable_tile(world, x, y, 2))
}

/// What a Pool or Water press does: whether it starts the drag, and what
/// it plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaterPress {
    /// Starts the drag and plays `UI_bld_dragtool_mousedown`, direct.
    Drag,
    /// Starts the drag without a sound.
    Quiet,
    /// Starts no drag and plays the tool's limited `UI_error`
    /// (`0x492a72`).
    Refused,
    /// Starts no drag, without a sound.
    Stopped,
}

impl WaterPress {
    /// Whether the press starts the drag (the drag object `+0x34`).
    fn drags(self) -> bool {
        matches!(self, WaterPress::Drag | WaterPress::Quiet)
    }
}

/// What a Pool or Water press on the ground floor does (`0x48effb`,
/// `0x497774`), from what the press's tile allows.
///
/// The press's tile and its `+[1, 1]` corner must lie inside the lot's
/// inner edge (`[world + 0x70] + 1 ..= [world + 0x74] - 1` across,
/// `+0x78`/`+0x7c` down, `0x48f085..0x48f0f6`); otherwise it shows message
/// 1 and stops, with no sound (`0x48f286`), before the tool's check
/// (`in_lot`). The check is the validator of a one-tile drag on the press's
/// tile (`refused`), then the funds for a dig (`affordable`):
///
/// - Building (`0x48fa7b`, `0x498310`): a refusal shows its message,
///   plays the limited `UI_error` and stops (`0x48f175`, `0x4978ee`).
/// - Removing (`0x48fe8b`, `0x498127`): a refusal shows its message and
///   stops, with no sound (`0x48f17f..0x48f190`, `0x4978f8..0x497909`).
///
/// A press that gets through starts the drag. It plays the drag tool's
/// press when the tool's tile count (`+0x48`) is not 0 and it is not
/// removing (`+0x2c` is not 1, `0x48f265..0x48f27f`,
/// `0x4979de..0x4979f8`), as the Floor press does. A tile already dug
/// counts no tile (`0x48fa06`, `0x4980b2`), so a press there that the
/// check accepts drags in silence (`changes` is false).
fn water_press(
    in_lot: bool,
    removing: bool,
    refused: bool,
    affordable: bool,
    changes: bool,
) -> WaterPress {
    if !in_lot {
        return WaterPress::Stopped;
    }
    match (removing, refused || !affordable, changes) {
        (true, true, _) => WaterPress::Stopped,
        (true, false, _) => WaterPress::Quiet,
        (false, true, _) => WaterPress::Refused,
        (false, false, true) => WaterPress::Drag,
        (false, false, false) => WaterPress::Quiet,
    }
}
