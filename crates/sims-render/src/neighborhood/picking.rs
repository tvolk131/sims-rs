//! Hit tests and pick IDs, highlight colors and vacation badges.

use super::*;

impl NeighborhoodMap {
    /// Exact native silhouette hit-test (`0x5e4071` -> `0x5dd79a`) at screen
    /// `point` in a viewport of size `viewport`.
    ///
    /// Tests lots in reverse draw order (front-most wins) against each lot's
    /// widget bounds and active bitmap silhouette, without applying the
    /// `+0x230` draw clip (matching `0x5dc83c` / `0x5e4071`).
    pub fn hit_test(&self, viewport: [u32; 2], point: [i32; 2]) -> Option<u16> {
        let options = RenderOptions {
            viewport,
            hover_roofs_off: false,
            highlight_hovered: false,
            ..RenderOptions::default()
        };
        self.hit_test_with_options(&options, point)
    }

    /// Like [`Self::hit_test`], accounting for a hovered lot currently showing
    /// its roofs-off cutaway cell.
    pub fn hit_test_with_state(
        &self,
        viewport: [u32; 2],
        point: [i32; 2],
        hovered_lot: Option<u16>,
        hover_roofs_off: bool,
    ) -> Option<u16> {
        let options = RenderOptions {
            viewport,
            hovered_lot,
            hover_roofs_off,
            highlight_hovered: false,
            ..RenderOptions::default()
        };
        self.hit_test_with_options(&options, point)
    }

    /// Like [`Self::hit_test`], testing the exact active regular thumbnail
    /// (`[esi + 0xd8]`, possibly highlighted across its full two-cell strip
    /// width per `0x54f347..0x54f3e1`) selected by `options`, matching
    /// `0x54f2af` + `0x5e4071` + `0x5e40b4`. Bounds are checked before any
    /// highlight evaluation, and only the single sampled scanline is
    /// highlighted on hit candidates.
    pub fn hit_test_with_options(&self, options: &RenderOptions, point: [i32; 2]) -> Option<u16> {
        // Preserve native 1.91 unclipped picking (`0x5e4071`) at stock `800×600`
        // (and `<= 800×600`) and `1024×768` viewports, while clipping picking to
        // the drawn map bounds on arbitrary resized viewports so the surround
        // never exposes invisible overhanging lot hotspots.
        let is_arbitrary_framed = (options.viewport[0] > MAP_WIDTH
            || options.viewport[1] > MAP_HEIGHT)
            && options.viewport != [LARGE_FRAME_NATIVE_WIDTH, LARGE_FRAME_NATIVE_HEIGHT];
        if is_arbitrary_framed {
            let map_clip = self.lot_clip_for(options.viewport);
            if point[0] < map_clip[0]
                || point[0] >= map_clip[2]
                || point[1] < map_clip[1]
                || point[1] >= map_clip[3]
            {
                return None;
            }
        }
        let origin = self.map_origin_for(options.viewport);
        for lot in self.lots.iter().rev() {
            let fade = effective_roof_fade(lot.id, options);
            let a5 = fade_to_alpha(fade) >> 3;
            let highlight_565 = self.highlight_rgb_for(lot, options).map(pack_565);
            let draw_x = i64::from(origin[0]) + i64::from(lot.cell_origin[0]);
            let draw_y = i64::from(origin[1]) + i64::from(lot.cell_origin[1]);
            let lx = i64::from(point[0]) - draw_x;
            let ly = i64::from(point[1]) - draw_y;
            if lx < 0 || ly < 0 {
                continue;
            }
            let (ux, uy) = (lx as usize, ly as usize);
            let sample = |show_cutaway: bool| -> bool {
                let base = lot.active_surface(show_cutaway);
                if !base.is_valid() || ux >= base.width || uy >= base.height {
                    return false;
                }
                let pixel = match highlight_565 {
                    Some(rgb565) => highlight_lot_row_pixel(lot, uy, ux, show_cutaway, rgb565),
                    None => base.pixels[uy * base.width + ux],
                };
                pixel != COLOR_KEY_565
            };
            let hit = if a5 == 0 || lot.roofs_off.is_none() {
                sample(false)
            } else if a5 >= 31 {
                sample(true)
            } else {
                sample(false) || sample(true)
            };
            if hit {
                return Some(lot.id);
            }
        }
        None
    }

    /// Whether `lot` satisfies the native Vacation badge predicate: `0x54eb49`
    /// (`0x54f20e`: primary house has a secondary vacation stay, independent
    /// of zoning and checked on every map including Magic Town homes) or
    /// `0x54eb52..0x54eb64` (`0x54f24f`: Vacation Island lot occupied by a
    /// family's primary or secondary house).
    pub(super) fn has_vacation_badge(&self, lot: &MapLot) -> bool {
        // 0x54eb49..0x54eb64: primary home with vacation stay (0x54f20e) on any
        // map, or secondary/primary occupancy (0x54f24f) only on Vacation Island.
        lot.has_primary_vacation_stay
            || (self.kind == NeighborhoodKind::Vacation && lot.has_vacation_occupancy)
    }

    /// Returns the unhighlighted `[esi + 0x264]` vacation-badged surface and
    /// its cross-fade alpha (`1..=255`) when it replaces or cross-fades over
    /// `[esi + 0xd8]` for drawing (`0x54ec48..0x54ec91`).
    pub(super) fn vacation_badged_for_draw<'a>(
        &'a self,
        lot: &'a MapLot,
        options: &RenderOptions,
    ) -> Option<(&'a Surface565, u8)> {
        if !options.show_vacation_badges || !self.has_vacation_badge(lot) {
            return None;
        }
        let badged = lot.vacation_badged.as_ref()?;
        let alpha = fade_to_alpha(effective_vacation_fade(lot.id, options));
        if (alpha >> 3) > 0 {
            Some((badged, alpha))
        } else {
            None
        }
    }

    /// Marks `Canvas` pick IDs for `lot` consistent with [`Self::hit_test_with_options`].
    pub(super) fn mark_lot_pick_ids(
        &self,
        canvas: &mut Canvas,
        lot: &MapLot,
        options: &RenderOptions,
        draw_at: [i32; 2],
        map_clip: [i32; 4],
    ) {
        let a5 = fade_to_alpha(effective_roof_fade(lot.id, options)) >> 3;
        if a5 == 0 || lot.roofs_off.is_none() {
            let pick = self.resolved_pick_surface_for(lot, options, false);
            mark_surface_ids(canvas, &pick, draw_at, map_clip, lot.id);
        } else if a5 >= 31 {
            let pick = self.resolved_pick_surface_for(lot, options, true);
            mark_surface_ids(canvas, &pick, draw_at, map_clip, lot.id);
        } else {
            let from = self.resolved_pick_surface_for(lot, options, false);
            let to = self.resolved_pick_surface_for(lot, options, true);
            mark_surface_ids(canvas, &from, draw_at, map_clip, lot.id);
            mark_surface_ids(canvas, &to, draw_at, map_clip, lot.id);
        }
    }

    /// Returns the highlight outline RGB applied to `lot`'s regular thumbnail
    /// `[esi + 0xd8]` under `options`, if any (`0x54f28f`, `0x55d5e9..0x55d5ff`).
    pub(super) fn highlight_rgb_for(
        &self,
        lot: &MapLot,
        options: &RenderOptions,
    ) -> Option<[u8; 3]> {
        let is_hovered = options.hovered_lot == Some(lot.id);
        let explicit_highlight =
            options.highlighted_lots.contains(&lot.id) || (is_hovered && options.highlight_hovered);
        if explicit_highlight {
            Some(options.highlight_rgb)
        } else if self.kind == NeighborhoodKind::Unleashed
            && options.active_filter.is_some()
            && lot.zoning == LotZoning::Community
        {
            Some(COMMUNITY_FILTER_HIGHLIGHT_RGB)
        } else {
            None
        }
    }

    /// Resolves `lot`'s regular thumbnail surface `[esi + 0xd8]` (possibly
    /// highlighted across its full native two-cell strip width per
    /// `0x54f347..0x54f3e1`) for the requested `show_cutaway` cell.
    pub(super) fn resolved_pick_surface_for<'a>(
        &'a self,
        lot: &'a MapLot,
        options: &RenderOptions,
        show_cutaway: bool,
    ) -> ResolvedSurface<'a> {
        match self.highlight_rgb_for(lot, options) {
            Some(rgb) => {
                let can_cache = lot.normal.pixels.len() <= MAX_SURFACE_PIXELS
                    && lot
                        .roofs_off
                        .as_ref()
                        .is_none_or(|c| c.pixels.len() <= MAX_SURFACE_PIXELS);
                if !can_cache {
                    return ResolvedSurface::Cached(Arc::new(highlight_lot_cell(
                        lot,
                        show_cutaway,
                        rgb,
                    )));
                }
                let outline_565 = pack_565(rgb);
                let normal_fp = fingerprint_surface(&lot.normal);
                let cutaway_fp = lot.roofs_off.as_ref().map(fingerprint_surface);
                let key = (lot.id, show_cutaway, outline_565, normal_fp, cutaway_fp);
                {
                    let guard = render_cache().lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(entry) = guard.highlights.get(&key)
                        && entry.normal == lot.normal
                        && entry.cutaway.as_ref() == lot.roofs_off.as_ref()
                    {
                        return ResolvedSurface::Cached(Arc::clone(&entry.surface));
                    }
                }
                let built = Arc::new(highlight_lot_cell(lot, show_cutaway, rgb));
                let entry_bytes = surface_bytes(&lot.normal)
                    .saturating_add(lot.roofs_off.as_ref().map_or(0, surface_bytes))
                    .saturating_add(surface_bytes(&built));
                if entry_bytes <= MAX_RENDER_CACHE_BYTES {
                    let mut guard = render_cache().lock().unwrap_or_else(|e| e.into_inner());
                    if guard.highlights.len() >= MAX_HIGHLIGHT_CACHE_ENTRIES
                        || guard
                            .base_bytes()
                            .saturating_add(guard.highlight_bytes)
                            .saturating_add(entry_bytes)
                            > MAX_RENDER_CACHE_BYTES
                    {
                        guard.clear_highlights();
                    }
                    if guard.base_bytes().saturating_add(entry_bytes) > MAX_RENDER_CACHE_BYTES {
                        guard.base = None;
                    }
                    if let Some(old) = guard.highlights.insert(
                        key,
                        CachedHighlight {
                            normal: lot.normal.clone(),
                            cutaway: lot.roofs_off.clone(),
                            surface: Arc::clone(&built),
                            bytes: entry_bytes,
                        },
                    ) {
                        guard.highlight_bytes = guard.highlight_bytes.saturating_sub(old.bytes);
                    }
                    guard.highlight_bytes = guard.highlight_bytes.saturating_add(entry_bytes);
                }
                ResolvedSurface::Cached(built)
            }
            None => ResolvedSurface::Borrowed(lot.active_surface(show_cutaway)),
        }
    }
}
