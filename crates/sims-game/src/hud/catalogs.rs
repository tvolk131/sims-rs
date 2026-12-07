//! The Buy and Build catalogs, their layouts, prices and swatches, and the dispose popup.

use super::*;

impl Hud {
    /// Loads the residential Buy Mode catalog on first use and returns it.
    pub fn ensure_buy_catalog(&mut self, assets: &Assets) -> &BuyCatalog {
        self.buy_catalog.get_or_insert_with(|| {
            load_buy_catalog(
                assets,
                &self.rating_labels,
                &self.sell_labels,
                self.category_labels.as_ref(),
            )
        })
    }

    /// The residential Buy Mode catalog, once loaded.
    pub fn buy_catalog(&self) -> Option<&BuyCatalog> {
        self.buy_catalog.as_ref()
    }

    /// The Buy Mode catalog strip layout as last built.
    pub fn buy_layout(&self) -> &BuyLayout {
        &self.buy_layout
    }

    /// The active `cWinDisposePopup` (`0x66b25c`) as last laid out in Buy or
    /// Build Mode, if any.
    pub fn dispose_popup(&self) -> Option<&sims_ui::buy::SellPrompt> {
        self.dispose_popup.as_ref()
    }

    /// Loads the `UIGraphics` splash bitmaps for `kind` (`0x4fc416`) on demand
    /// from the active install archive (returns empty [`Art`] if unavailable).
    pub fn load_travel_splash_art(&self, kind: sims_ui::loading::TravelSplashKind) -> Art {
        let mut art = Art::default();
        if let Some(ui) = &self.ui {
            let (std_id, big_id) = kind.bitmap_ids();
            art.load_optional(ui, US_ENGLISH, std_id);
            if big_id != std_id {
                art.load_optional(ui, US_ENGLISH, big_id);
            }
        }
        art
    }

    /// Updates the cached `cWinDisposePopup` (`0x66b25c`) layout for the
    /// current Buy or Build Mode strip (`x = 220`, `y = height - 100`).
    pub fn layout_dispose_popup(&mut self, size: [i32; 2], sell: Option<&SellInfo>) {
        if matches!(self.controls.mode, Mode::Buy | Mode::Build)
            && self.controls.expanded
            && let Some(info) = sell
        {
            self.dispose_popup = Some(buy::layout_dispose_popup(size, &self.sell_labels, info));
            if self.controls.options.graphics.interface_effects {
                let _ = self
                    .dispose_slide
                    .offset_y(true, self.last_clock_us, hud::STRIP);
            } else {
                self.dispose_slide.snap(true);
            }
        } else {
            self.dispose_popup = None;
            self.dispose_slide.reset();
        }
    }

    /// Returns the currently visible screen rectangle of `prompt`, clipped by
    /// the active vertical slide-up offset (`0x50cf8b..0x50d031`) when
    /// `GraphicsOptions::interface_effects` is enabled. Returns `None` while
    /// the popup has 0 visible rows so clicks/drops on an empty strip cannot
    /// prematurely sell the held object.
    fn dispose_popup_visible_rect(&self, prompt: &buy::SellPrompt) -> Option<Rect> {
        let offset = if self.controls.options.graphics.interface_effects {
            self.dispose_slide
                .current_offset_y(self.last_clock_us, prompt.rect.height)
        } else {
            0
        };
        let visible_h = prompt.rect.height - offset;
        (visible_h > 0).then(|| {
            Rect::new(
                prompt.rect.x,
                prompt.rect.y + offset,
                prompt.rect.width,
                visible_h,
            )
        })
    }

    /// Whether `point` lies over the visible `cWinDisposePopup` (`0x66b25c`,
    /// `x >= 220` and `y >= height - STRIP + slide_offset`) in expanded Buy or
    /// Build Mode, where clicking or dropping a held existing object sells it
    /// (`0x50d047` → `0x4cf97a` → `0x487e18`). Requires an actually laid-out,
    /// visible popup (never falls back to an unrendered strip).
    pub fn over_dispose_popup(&self, _size: [i32; 2], point: [i32; 2]) -> bool {
        if !matches!(self.controls.mode, Mode::Buy | Mode::Build)
            || !self.controls.expanded
            || self.camera_strip_open
        {
            return false;
        }
        self.dispose_popup
            .as_ref()
            .and_then(|prompt| self.dispose_popup_visible_rect(prompt))
            .is_some_and(|r| r.contains(point[0], point[1]))
    }

    /// Whether `point` lies over the expanded Buy Mode catalog / visible sell
    /// strip (`cWinCatalog` / `cWinDisposePopup`, `x >= 220` and
    /// `y >= height - STRIP`), where clicking or dropping a held object sells
    /// it (`0x50d047` → `0x4cf97a` → `0x487e18`). Uses the 100 px strip height
    /// (`hud::STRIP`), NOT the 150 px left-cluster container (`hud::TALL_STRIP`),
    /// so releasing in the house viewport above `y = height - 100` never
    /// triggers a sale.
    pub fn over_buy_catalog(&self, size: [i32; 2], point: [i32; 2]) -> bool {
        if self.controls.mode != Mode::Buy || !self.controls.expanded || self.camera_strip_open {
            return false;
        }
        if let Some(prompt) = self
            .buy_layout
            .sell_prompt
            .as_ref()
            .or(self.dispose_popup.as_ref())
        {
            return self
                .dispose_popup_visible_rect(prompt)
                .is_some_and(|r| r.contains(point[0], point[1]));
        }
        let top = size[1] - hud::STRIP;
        point[0] >= buy::DISPOSE_POPUP_X
            && point[0] < size[0]
            && point[1] >= top
            && point[1] < size[1]
    }

    /// Lays out the Buy Mode catalog strip (or active Hand Tool sell prompt)
    /// for `size` and `world` (or clears it outside expanded Buy Mode),
    /// automatically selecting the lot's residential or expansion commercial
    /// catalog zone (`0x4cb8e7..0x4cbaa8`) and syncing `self.buy_state.page`.
    pub fn layout_buy(
        &mut self,
        size: [i32; 2],
        world: &World,
        assets: &Assets,
        sell: Option<&SellInfo>,
    ) {
        self.layout_buy_for_lot(size, world, None, assets, sell);
    }

    /// Like [`Hud::layout_buy`], using the lot's neighborhood zoning (`Some(1)`
    /// residential, `Some(2)` community) to distinguish Old Town community lots
    /// (`BuyZone::Community`) from residential lots (`BuyZone::Residential`).
    pub fn layout_buy_for_lot(
        &mut self,
        size: [i32; 2],
        world: &World,
        lot_zoning: Option<i32>,
        assets: &Assets,
        sell: Option<&SellInfo>,
    ) {
        if self.controls.mode != Mode::Buy || !self.controls.expanded {
            self.buy_layout = BuyLayout::default();
            return;
        }
        let lot_id = world.globals.get(10).copied().unwrap_or(0);
        let zone = sims_ui::buy::BuyZone::for_lot(lot_id, lot_zoning);
        self.buy_state.set_zone(zone);
        let catalog = self.buy_catalog.get_or_insert_with(|| {
            load_buy_catalog(
                assets,
                &self.rating_labels,
                &self.sell_labels,
                self.category_labels.as_ref(),
            )
        });
        let funds = sims_vm::available_funds(world);
        let layout = buy::layout_with_sell(size, catalog, &self.buy_state, &self.art, funds, sell);
        self.buy_state.page = layout.page;
        self.dispose_popup = layout.sell_prompt.clone();
        if self.dispose_popup.is_some() {
            if self.controls.options.graphics.interface_effects {
                let _ = self
                    .dispose_slide
                    .offset_y(true, self.last_clock_us, hud::STRIP);
            } else {
                self.dispose_slide.snap(true);
            }
        } else {
            self.dispose_slide.reset();
        }
        self.buy_layout = layout;
    }

    /// Clears the cached Buy Mode strip layout (e.g. when leaving Buy Mode).
    pub fn clear_buy_layout(&mut self) {
        self.buy_layout = BuyLayout::default();
        self.dispose_popup = None;
        self.dispose_slide.reset();
    }

    /// Loads the Build Mode catalog on first use and returns it.
    pub fn ensure_build_catalog(&mut self, assets: &Assets) -> &BuildCatalog {
        let install = &self.install;
        self.build_catalog.get_or_insert_with(|| {
            let builtin_floors = assets.builtin_floor_ids();
            let builtin_walls = assets.builtin_wall_ids();
            BuildCatalog::load(
                install,
                assets.index(),
                assets.catalog(),
                &builtin_floors,
                &builtin_walls,
                assets.floor_plugins(),
                assets.wall_plugins(),
            )
        })
    }

    /// Returns Architecture pricing tables for `sims_vm` Build Mode edits.
    pub fn build_prices(&mut self, assets: &Assets) -> sims_vm::BuildPrices {
        let catalog = self.ensure_build_catalog(assets);
        sims_vm::BuildPrices {
            styles: catalog.style_prices.clone(),
            floors: catalog.floor_prices.clone(),
            walls: catalog.wall_prices.clone(),
        }
    }

    /// Returns Terrain / Water / Pool pricing tables for `sims_vm` Build Mode Part 2 edits.
    pub fn tool_prices(&mut self, assets: &Assets) -> sims_vm::ToolPrices {
        let catalog = self.ensure_build_catalog(assets);
        sims_vm::ToolPrices {
            terrain_raise: catalog.terrain_price(TerrainSubtool::Raise),
            terrain_lower: catalog.terrain_price(TerrainSubtool::Lower),
            terrain_level: catalog.terrain_price(TerrainSubtool::Level),
            grass: catalog.terrain_price(TerrainSubtool::Grass),
            pool: catalog.pool_price(),
            water: catalog.water_price(),
        }
    }

    /// The Build Mode catalog, once loaded.
    pub fn build_catalog(&self) -> Option<&BuildCatalog> {
        self.build_catalog.as_ref()
    }

    /// The standard OK label (`STR# 142` entry 1), if the install has it.
    pub fn ok_label(&self) -> Option<&str> {
        self.labels.label(1)
    }

    /// The global tuning the house panel and the Budget dialog read.
    pub fn house_tuning(&self) -> &house::Tuning {
        &self.house
    }

    /// The lot's values as its statistics would store them now
    /// (0x444cb9, [`house::Values::read`]): the objects' worked out from
    /// the lot as it is, reading the definitions of types not read yet,
    /// and the architecture's as the simulation keeps it (its prices are
    /// not loaded here). Nothing in the world changes.
    pub fn lot_values(&mut self, world: &World, assets: &Assets) -> house::Values {
        self.kinds.learn(world, assets.index(), assets.catalog());
        house::Values {
            objects: house::Values::read(world, &self.kinds, &house::Prices::default()).objects,
            architecture: world.budget.architecture_value,
        }
    }

    /// Install handle owned by the HUD (used for lazy `RoofCatalog` and shop strings).
    pub fn install(&self) -> &Install {
        &self.install
    }

    /// Hit-tests Build Mode Part 2 subtools (Terrain / Water / Roof pitch &
    /// pattern slots and narrow-viewport tool pagination).
    pub fn press_build_subtool(&self, point: [i32; 2]) -> Option<BuildSubtoolAction> {
        if self.controls.mode != Mode::Build || !self.controls.expanded {
            return None;
        }
        self.build_layout.press_subtool(point)
    }

    /// Enables or disables the Camera subpanel's Photo Album action (`CamViewAlbum`, `1105`).
    pub fn set_album_button_enabled(&mut self, enabled: bool) {
        self.album_button_enabled = enabled;
        self.camera_state.album_enabled = enabled;
        if !enabled {
            self.camera_panel.clear_pointer();
        }
    }

    /// Updates the highlighted state of the Roof camera toggle (`Camera::Roof`).
    pub fn set_roof_view(&mut self, on: bool) {
        self.roof_view = on;
    }

    /// The Build Mode catalog strip layout as last built.
    pub fn build_layout(&self) -> &BuildLayout {
        &self.build_layout
    }

    /// Lays out the Build Mode strip (`cWinArch`) for `size` and `world`,
    /// syncing `self.build_state.page` and `tool_page` to the clamped page numbers.
    ///
    /// The catalog's popup card follows the pointer. When this layout puts
    /// the card up and the last one did not, it plays `UI_whoosh`, as
    /// `cWinCatalogPopup::Show` (`0x508387`) does when the popup was not
    /// already up (vtable `+0x38`, `0x5083b3..0x5083e3`). cWinArch's hover
    /// (message `0x13`, `0x529be3`) shows it, through the call at
    /// `0x529c5e`, for four of its tool buttons and for its catalog and
    /// subtool entries (`0x529c68..0x529ccb`); `0x529f2b` re-shows only a
    /// card already up. A card already up only changes its entry, so
    /// moving from one entry to the next plays nothing. Leaving
    /// Build Mode, collapsing the panel or loading a lot puts the card
    /// down.
    pub fn layout_build(
        &mut self,
        size: [i32; 2],
        world: &World,
        assets: &Assets,
        can_undo: bool,
        can_redo: bool,
    ) {
        if self.controls.mode != Mode::Build || !self.controls.expanded {
            self.build_layout = BuildLayout::default();
            return;
        }
        let card_was_shown = self.build_layout.card_shown();
        let install = &self.install;
        let catalog = self.build_catalog.get_or_insert_with(|| {
            let builtin_floors = assets.builtin_floor_ids();
            let builtin_walls = assets.builtin_wall_ids();
            BuildCatalog::load(
                install,
                assets.index(),
                assets.catalog(),
                &builtin_floors,
                &builtin_walls,
                assets.floor_plugins(),
                assets.wall_plugins(),
            )
        });
        let funds = sims_vm::available_funds(world);
        let layout = build::layout(
            size,
            catalog,
            &self.build_state,
            &self.art,
            funds,
            can_undo,
            can_redo,
            self.controls.pointer,
        );
        self.build_state.page = layout.page;
        self.build_state.tool_page = layout.tool_page;
        if layout.card_shown() && !card_was_shown {
            self.play(WHOOSH);
        }
        self.build_layout = layout;
    }

    /// Decodes and caches 45×45 swatch thumbnails for any visible Build Mode
    /// floor, wallpaper, or wall/fence slots in `self.build_layout`.
    pub fn ensure_build_swatches(&mut self, assets: &mut Assets) {
        if self.controls.mode != Mode::Build || !self.controls.expanded {
            return;
        }
        let mut needed: Vec<BuildItemId> = self
            .build_layout
            .widgets
            .iter()
            .filter_map(|w| match w.kind {
                BuildWidgetKind::Slot { item, .. } => Some(item),
                BuildWidgetKind::Button { .. } => None,
            })
            .collect();
        if let Some(card) = &self.build_layout.popup {
            needed.push(card.item);
        }
        for item in needed {
            if self.build_swatches.contains(item) {
                continue;
            }
            let image = match item {
                BuildItemId::Floor(key) => {
                    if let Some(img) = assets.floor(key, 0) {
                        Some(render_image_to_swatch(img))
                    } else {
                        assets.floor(key, 1).map(render_image_to_swatch)
                    }
                }
                BuildItemId::Wallpaper(key) => [2, 1, 0].into_iter().find_map(|zoom| {
                    assets
                        .pattern(key, zoom)
                        .map(|frames| render_wallpaper_swatch(&frames[2]))
                }),
                BuildItemId::WallStyle(style_id) => {
                    let pat = sims_vm::WallStyle::from_style_id(style_id)
                        .map(sims_vm::WallStyle::default_pattern)
                        .unwrap_or(0);
                    if let Some(frames) = assets.pattern(pat, 0) {
                        let pat_img = frames[0].clone();
                        if let Some(shapes) = assets.shape(style_id, false, 0) {
                            Some(render_wall_swatch(&pat_img, &shapes[0]))
                        } else {
                            Some(render_image_to_swatch(&pat_img))
                        }
                    } else {
                        None
                    }
                }
                BuildItemId::Object(_) => None,
            };
            if let Some(img) = image {
                self.build_swatches.insert(item, img);
            }
        }
    }
}

fn load_buy_catalog(
    assets: &Assets,
    rating_labels: &RatingLabels,
    sell_labels: &SellLabels,
    category_labels: Option<&BuyLabels>,
) -> BuyCatalog {
    let catalog = BuyCatalog::load(assets.index(), assets.catalog())
        .with_rating_labels(rating_labels.clone())
        .with_sell_labels(sell_labels.clone());
    match category_labels {
        Some(labels) => catalog.with_category_labels(labels.clone()),
        None => catalog,
    }
}

/// Scales/crops a `sims_render::Image` (RGBA) to fit cleanly inside a 41×41
/// Build Mode catalog swatch (`sims_formats::bitmap::Image`).
fn render_image_to_swatch(src: &sims_render::Image) -> sims_formats::bitmap::Image {
    let max_dim = 41usize;
    let sw = src.width.max(1);
    let sh = src.height.max(1);
    let scale = (max_dim as f32 / sw as f32)
        .min(max_dim as f32 / sh as f32)
        .min(1.0);
    let dw = ((sw as f32 * scale).round() as usize).clamp(1, max_dim);
    let dh = ((sh as f32 * scale).round() as usize).clamp(1, max_dim);
    let mut pixels = vec![0u8; dw * dh * 4];
    for y in 0..dh {
        let sy = ((y * sh) / dh).min(sh - 1);
        for x in 0..dw {
            let sx = ((x * sw) / dw).min(sw - 1);
            let si = (sy * sw + sx) * 4;
            let di = (y * dw + x) * 4;
            pixels[di..di + 4].copy_from_slice(&src.rgba[si..si + 4]);
        }
    }
    sims_formats::bitmap::Image {
        width: dw as u32,
        height: dh as u32,
        rgba: pixels,
    }
}

/// Side of the square a wallpaper swatch is fitted into: the 41 px slot
/// interior less a 2 px margin (oracle `build-wallpaper.png`: 19.7×37 at
/// 615.6..635.4, 677..713 in a slot at 603, 673).
const WALLPAPER_SWATCH_BOX: f32 = 37.0;

/// A wallpaper's catalog swatch: the pattern's flat, camera-facing frame
/// (frame 2, the diagonal wall) scaled to fit [`WALLPAPER_SWATCH_BOX`],
/// centred in a [`sims_ui::thumbnail::SIZE`] slot, with area-averaged
/// sampling so its edges blend like the original's.
fn render_wallpaper_swatch(src: &sims_render::Image) -> sims_formats::bitmap::Image {
    let cell = sims_ui::thumbnail::SIZE as usize;
    let (sw, sh) = (src.width.max(1) as f32, src.height.max(1) as f32);
    let scale = (WALLPAPER_SWATCH_BOX / sw).min(WALLPAPER_SWATCH_BOX / sh);
    let ox = (cell as f32 - sw * scale) / 2.0;
    let oy = (cell as f32 - sh * scale) / 2.0;
    let area = 1.0 / (scale * scale);
    let mut rgba = vec![0u8; cell * cell * 4];
    for v in 0..cell {
        let y0 = ((v as f32 - oy) / scale).max(0.0);
        let y1 = ((v as f32 + 1.0 - oy) / scale).min(sh);
        if y1 <= y0 {
            continue;
        }
        for u in 0..cell {
            let x0 = ((u as f32 - ox) / scale).max(0.0);
            let x1 = ((u as f32 + 1.0 - ox) / scale).min(sw);
            if x1 <= x0 {
                continue;
            }
            let (mut a_sum, mut rgb) = (0.0f32, [0.0f32; 3]);
            for sy in y0.floor() as usize..(y1.ceil() as usize).min(src.height) {
                let wy = (y1.min(sy as f32 + 1.0) - y0.max(sy as f32)).max(0.0);
                for sx in x0.floor() as usize..(x1.ceil() as usize).min(src.width) {
                    let wx = (x1.min(sx as f32 + 1.0) - x0.max(sx as f32)).max(0.0);
                    let i = (sy * src.width + sx) * 4;
                    let a = f32::from(src.rgba[i + 3]) / 255.0 * wx * wy;
                    a_sum += a;
                    for (c, value) in rgb.iter_mut().enumerate() {
                        *value += f32::from(src.rgba[i + c]) * a;
                    }
                }
            }
            if a_sum <= 0.0 {
                continue;
            }
            let di = (v * cell + u) * 4;
            for c in 0..3 {
                rgba[di + c] = (rgb[c] / a_sum).round().clamp(0.0, 255.0) as u8;
            }
            rgba[di + 3] = (a_sum / area * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    sims_formats::bitmap::Image {
        width: cell as u32,
        height: cell as u32,
        rgba,
    }
}

/// Masks a wall pattern sprite with a wall shape sprite and scales it into a
/// Build Mode catalog swatch.
fn render_wall_swatch(
    pat: &sims_render::Image,
    shape: &sims_render::Image,
) -> sims_formats::bitmap::Image {
    let w = pat.width.min(shape.width);
    let h = pat.height.min(shape.height);
    if w == 0 || h == 0 {
        return render_image_to_swatch(pat);
    }
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let pi = (y * pat.width + x) * 4;
            let si = (y * shape.width + x) * 4;
            let di = (y * w + x) * 4;
            let alpha = shape.rgba[si + 3];
            rgba[di] = pat.rgba[pi];
            rgba[di + 1] = pat.rgba[pi + 1];
            rgba[di + 2] = pat.rgba[pi + 2];
            rgba[di + 3] = ((u16::from(pat.rgba[pi + 3]) * u16::from(alpha)) / 255) as u8;
        }
    }
    let masked = sims_render::Image {
        width: w,
        height: h,
        rgba,
        depth: None,
    };
    render_image_to_swatch(&masked)
}
