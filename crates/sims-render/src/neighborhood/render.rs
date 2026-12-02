//! Drawing a neighborhood map: damage tracking, its lots and the overlays
//! drawn after them.

use super::*;

impl NeighborhoodMap {
    /// Renders the neighborhood map screen into an existing [`Canvas`].
    ///
    /// Sets `canvas.set_id(Some(lot.id))` for each lot's opaque pixels so
    /// [`Canvas::id_at`] agrees with [`Self::hit_test_with_options`] inside
    /// the clipped `800×600` lot rectangle from the centered backdrop origin.
    pub fn render_into(&self, canvas: &mut Canvas, options: &RenderOptions) {
        let _ = self.render_into_with_damage(canvas, options);
    }

    /// Like [`Self::render_into`], additionally returning the clipped screen
    /// rectangles of all dynamically composited lots when the static base layer
    /// cache hit (`Some(dynamic_rects)`), or `None` when the full base layer
    /// was rebuilt (or uncached). Callers can union `prev_dynamic_rects ∪
    /// cur_dynamic_rects` for safe partial damage presentation when static
    /// overlays (water wave frame, chrome, dialogs) did not change.
    pub fn render_into_with_damage(
        &self,
        canvas: &mut Canvas,
        options: &RenderOptions,
    ) -> Option<Vec<Rect>> {
        if canvas.width == 0 || canvas.height == 0 || !canvas.has_pixel_storage() {
            return None;
        }
        if canvas.width.saturating_mul(canvas.height) > MAX_SURFACE_PIXELS {
            self.render_into_uncached(canvas, options);
            return None;
        }

        let viewport = [canvas.width as u32, canvas.height as u32];
        let origin = self.map_origin_for(viewport);
        let full_clip = [0, 0, canvas.width as i32, canvas.height as i32];
        let backdrop_clip = self.backdrop_clip_for(viewport);
        let map_clip = self.lot_clip_for(viewport);
        let overlay_keyed = !self.opaque_overlays;

        // Partition lots into static base-layer lots and dynamic lots.
        // Any lot that is hovered, fading, or badged is dynamic, AND any later
        // lot in Z-order whose clipped screen bounds overlap an earlier dynamic
        // lot is also marked dynamic so both Z-order and overhanging-roof
        // backdrop cross-fading remain 100% bit-exact.
        let mut excluded = vec![false; self.lots.len()];
        let mut excluded_rects: Vec<[i64; 4]> = Vec::new();
        let clip_x0 = i64::from(map_clip[0]).clamp(0, canvas.width as i64);
        let clip_y0 = i64::from(map_clip[1]).clamp(0, canvas.height as i64);
        let clip_x1 = i64::from(map_clip[2]).clamp(clip_x0, canvas.width as i64);
        let clip_y1 = i64::from(map_clip[3]).clamp(clip_y0, canvas.height as i64);
        let mut static_count = 0usize;
        for (i, lot) in self.lots.iter().enumerate() {
            let (nw, nh) = valid_drawable_size(&lot.normal);
            let (cw, ch) = lot.roofs_off.as_ref().map_or((0, 0), valid_drawable_size);
            let (bw, bh) = lot
                .vacation_badged
                .as_ref()
                .map_or((0, 0), valid_drawable_size);
            let max_w = i64::try_from(nw.max(cw).max(bw)).unwrap_or(i64::MAX);
            let max_h = i64::try_from(nh.max(ch).max(bh)).unwrap_or(i64::MAX);
            let ax = i64::from(origin[0].saturating_add(lot.cell_origin[0]));
            let ay = i64::from(origin[1].saturating_add(lot.cell_origin[1]));
            let rx0 = ax.clamp(clip_x0, clip_x1);
            let ry0 = ay.clamp(clip_y0, clip_y1);
            let rx1 = ax.saturating_add(max_w).clamp(rx0, clip_x1);
            let ry1 = ay.saturating_add(max_h).clamp(ry0, clip_y1);
            let non_empty = rx0 < rx1 && ry0 < ry1;

            let inherently_dynamic = options.hovered_lot == Some(lot.id)
                || options
                    .lot_roof_fades
                    .get(&lot.id)
                    .is_some_and(|&f| (fade_to_alpha(f) >> 3) > 0)
                || self.vacation_badged_for_draw(lot, options).is_some();

            let overlaps_dynamic = non_empty
                && excluded_rects
                    .iter()
                    .any(|r| rx0 < r[2] && r[0] < rx1 && ry0 < r[3] && r[1] < ry1);

            if inherently_dynamic || overlaps_dynamic {
                excluded[i] = true;
                if non_empty {
                    excluded_rects.push([rx0, ry0, rx1, ry1]);
                }
            } else {
                static_count += 1;
            }
        }

        let draw_outer_frame = viewport[0] > MAP_WIDTH || viewport[1] > MAP_HEIGHT;
        let active_large_frame = if draw_outer_frame {
            self.large_frame.as_ref()
        } else {
            None
        };
        let pre_lot_wave = if !self.kind.waves_draw_after_lots() {
            options
                .water_frame
                .and_then(|frame_idx| self.wave_for_frame(frame_idx))
        } else {
            None
        };

        let mut hit = false;
        {
            let guard = render_cache().lock().unwrap_or_else(|e| e.into_inner());
            if let Some(cached) = &guard.base
                && cached.matches(
                    viewport,
                    self,
                    options,
                    active_large_frame,
                    pre_lot_wave,
                    &excluded,
                    static_count,
                )
            {
                canvas.restore_pixels_from(&cached.canvas, [0, 0, 0]);
                hit = true;
            }
        }

        if !hit {
            canvas.clear([0, 0, 0]);
            canvas.set_id(None);

            // 1. Outer Neighborhood frame:
            //    - `800×600` (or `<= 800×600`): omitted (exact native fast path).
            //    - `1024×768`: blitted 1:1 at `[0, 0]` (exact native fast path).
            //    - Any other viewport exceeding `800×600` in width or height:
            //      seamless viewport-sized beveled surround + map drop shadow.
            if draw_outer_frame {
                render_outer_frame(
                    canvas,
                    active_large_frame,
                    viewport,
                    origin,
                    [self.backdrop.width, self.backdrop.height],
                    full_clip,
                );
            }

            // 2. Map backdrop at centered origin (0x556db7..0x556ddc, 0x568fa7..0x568fe6).
            blit_surface_to_canvas(canvas, &self.backdrop, origin, backdrop_clip, false, None);

            // 3. Pre-lot water wave overlay.
            if let Some(wave) = pre_lot_wave {
                if self.kind == NeighborhoodKind::Classic {
                    blit_surface_stretched_to_canvas(
                        canvas,
                        wave,
                        origin,
                        [self.backdrop.width, self.backdrop.height],
                        full_clip,
                        overlay_keyed,
                    );
                } else {
                    let [wx, wy] = self.kind.wave_offset();
                    let at = [origin[0].saturating_add(wx), origin[1].saturating_add(wy)];
                    blit_surface_to_canvas(canvas, wave, at, full_clip, overlay_keyed, None);
                }
            }

            // 4a. Static lots baked into the reusable base layer.
            for (i, lot) in self.lots.iter().enumerate() {
                if excluded[i] {
                    continue;
                }
                self.draw_lot_to_canvas(canvas, lot, options, origin, map_clip);
            }

            canvas.set_id(None);

            let mut base_bytes = canvas
                .width
                .saturating_mul(canvas.height)
                .saturating_mul(CANVAS_BYTES_PER_PIXEL)
                .saturating_add(surface_bytes(&self.backdrop))
                .saturating_add(active_large_frame.map_or(0, surface_bytes))
                .saturating_add(pre_lot_wave.map_or(0, surface_bytes));
            for (index, lot) in self.lots.iter().enumerate() {
                if excluded[index] {
                    continue;
                }
                base_bytes = base_bytes.saturating_add(surface_bytes(&lot.normal));
                if self.highlight_rgb_for(lot, options).is_some() {
                    base_bytes =
                        base_bytes.saturating_add(lot.roofs_off.as_ref().map_or(0, surface_bytes));
                }
                if base_bytes > MAX_RENDER_CACHE_BYTES {
                    break;
                }
            }
            if base_bytes <= MAX_RENDER_CACHE_BYTES {
                let mut static_lots = Vec::with_capacity(static_count);
                for (index, lot) in self.lots.iter().enumerate() {
                    if excluded[index] {
                        continue;
                    }
                    let highlight_565 = self.highlight_rgb_for(lot, options).map(pack_565);
                    static_lots.push(CachedStaticLot {
                        index,
                        id: lot.id,
                        cell_origin: lot.cell_origin,
                        highlight_565,
                        normal: lot.normal.clone(),
                        cutaway: highlight_565.and_then(|_| lot.roofs_off.clone()),
                    });
                }
                let mut guard = render_cache().lock().unwrap_or_else(|e| e.into_inner());
                if base_bytes.saturating_add(guard.highlight_bytes) > MAX_RENDER_CACHE_BYTES {
                    guard.clear_highlights();
                }
                let mut snap = guard
                    .base
                    .take()
                    .map(|b| b.canvas)
                    .unwrap_or_else(|| Canvas::new(canvas.width, canvas.height, [0, 0, 0]));
                snap.snapshot_pixels_from(canvas);
                guard.base = Some(CachedBaseLayer {
                    viewport,
                    kind: self.kind,
                    opaque_overlays: self.opaque_overlays,
                    large_frame: active_large_frame.cloned(),
                    backdrop: self.backdrop.clone(),
                    pre_lot_wave: pre_lot_wave.cloned(),
                    static_lots,
                    canvas: snap,
                    bytes: base_bytes,
                });
            }
        }

        // 4b. Dynamic lots (hovered, fading, badged, and overlapping later Z-order lots).
        for (i, lot) in self.lots.iter().enumerate() {
            if !excluded[i] {
                continue;
            }
            self.draw_lot_to_canvas(canvas, lot, options, origin, map_clip);
        }

        self.render_post_lot_overlays(canvas, options, origin, full_clip, map_clip, overlay_keyed);
        canvas.set_id(None);
        if hit && options.active_filter.is_none() && !options.show_occupancy_markers {
            Some(
                excluded_rects
                    .into_iter()
                    .map(|[x0, y0, x1, y1]| [x0 as i32, y0 as i32, x1 as i32, y1 as i32])
                    .collect(),
            )
        } else {
            None
        }
    }

    pub(super) fn render_into_uncached(&self, canvas: &mut Canvas, options: &RenderOptions) {
        if canvas.width == 0
            || canvas.height == 0
            || canvas
                .width
                .checked_mul(canvas.height)
                .is_none_or(|n| canvas.color.len() < n)
        {
            return;
        }
        let viewport = [canvas.width as u32, canvas.height as u32];
        let origin = self.map_origin_for(viewport);
        let full_clip = [0, 0, canvas.width as i32, canvas.height as i32];
        let backdrop_clip = self.backdrop_clip_for(viewport);
        let map_clip = self.lot_clip_for(viewport);
        let overlay_keyed = !self.opaque_overlays;

        canvas.clear([0, 0, 0]);
        canvas.set_id(None);

        if viewport[0] > MAP_WIDTH || viewport[1] > MAP_HEIGHT {
            render_outer_frame(
                canvas,
                self.large_frame.as_ref(),
                viewport,
                origin,
                [self.backdrop.width, self.backdrop.height],
                full_clip,
            );
        }

        blit_surface_to_canvas(canvas, &self.backdrop, origin, backdrop_clip, false, None);

        if !self.kind.waves_draw_after_lots()
            && let Some(frame_idx) = options.water_frame
            && let Some(wave) = self.wave_for_frame(frame_idx)
        {
            if self.kind == NeighborhoodKind::Classic {
                blit_surface_stretched_to_canvas(
                    canvas,
                    wave,
                    origin,
                    [self.backdrop.width, self.backdrop.height],
                    full_clip,
                    overlay_keyed,
                );
            } else {
                let [wx, wy] = self.kind.wave_offset();
                let at = [origin[0].saturating_add(wx), origin[1].saturating_add(wy)];
                blit_surface_to_canvas(canvas, wave, at, full_clip, overlay_keyed, None);
            }
        }

        for lot in &self.lots {
            self.draw_lot_to_canvas(canvas, lot, options, origin, map_clip);
        }

        self.render_post_lot_overlays(canvas, options, origin, full_clip, map_clip, overlay_keyed);
        canvas.set_id(None);
    }

    fn draw_lot_to_canvas(
        &self,
        canvas: &mut Canvas,
        lot: &MapLot,
        options: &RenderOptions,
        origin: [i32; 2],
        map_clip: [i32; 4],
    ) {
        let draw_at = [
            origin[0].saturating_add(lot.cell_origin[0]),
            origin[1].saturating_add(lot.cell_origin[1]),
        ];
        if let Some((badged, alpha)) = self.vacation_badged_for_draw(lot, options) {
            // 0x54ec5a: native draws (or cross-fades) [esi + 0x264] directly
            // without applying highlight; picking (0x5e40b4) still tests the
            // regular thumbnail [esi + 0xd8], so record pick IDs from the
            // regular pick surface(s).
            if (alpha >> 3) >= 31 {
                blit_color_only(canvas, badged, draw_at, map_clip);
            } else {
                let from = self.resolved_pick_surface_for(lot, options, false);
                blit_crossfade_to_canvas(canvas, &from, badged, draw_at, map_clip, alpha, None);
            }
            self.mark_lot_pick_ids(canvas, lot, options, draw_at, map_clip);
        } else {
            let fade = effective_roof_fade(lot.id, options);
            let alpha = fade_to_alpha(fade);
            let a5 = alpha >> 3;
            if a5 == 0 || lot.roofs_off.is_none() {
                let surface = self.resolved_pick_surface_for(lot, options, false);
                blit_surface_to_canvas(canvas, &surface, draw_at, map_clip, true, Some(lot.id));
            } else if a5 >= 31 {
                let surface = self.resolved_pick_surface_for(lot, options, true);
                blit_surface_to_canvas(canvas, &surface, draw_at, map_clip, true, Some(lot.id));
            } else {
                let from = self.resolved_pick_surface_for(lot, options, false);
                let to = self.resolved_pick_surface_for(lot, options, true);
                blit_crossfade_to_canvas(
                    canvas,
                    &from,
                    &to,
                    draw_at,
                    map_clip,
                    alpha,
                    Some(lot.id),
                );
            }
        }
    }

    fn render_post_lot_overlays(
        &self,
        canvas: &mut Canvas,
        options: &RenderOptions,
        origin: [i32; 2],
        full_clip: [i32; 4],
        map_clip: [i32; 4],
        overlay_keyed: bool,
    ) {
        // 5. Vacation Island foreground port & trees overlays (5442, 5443)
        //    at 0x56bac8..0x56bb5d: drawn only when BOTH port and trees are
        //    present, using each overlay's own dimensions with a null clip
        //    (0x56baf4, 0x56bb29).
        if options.show_vacation_overlays
            && self.kind == NeighborhoodKind::Vacation
            && let (Some(port), Some(trees)) = (&self.vacation_port, &self.vacation_trees)
        {
            blit_color_only_mode(canvas, port, origin, full_clip, overlay_keyed);
            blit_color_only_mode(canvas, trees, origin, full_clip, overlay_keyed);
        }

        // 6. Post-lot water wave overlay for Downtown (0x54caf5..0x54cb3e,
        //    ping-pong over slots 0..=4, null clip), Vacation (0x56baa5..0x56bb92,
        //    ping-pong over slots 0..=4, null clip), and Magic Town (0x554ff6 at (0, 62)).
        if self.kind.waves_draw_after_lots()
            && let Some(frame_idx) = options.water_frame
            && let Some(wave) = self.wave_for_frame(frame_idx)
        {
            let [wx, wy] = self.kind.wave_offset();
            let at = [origin[0].saturating_add(wx), origin[1].saturating_add(wy)];
            blit_color_only_mode(canvas, wave, at, full_clip, overlay_keyed);
        }

        // 7. Optional residential occupied/vacant status markers.
        if options.show_occupancy_markers {
            for lot in &self.lots {
                let marker_rgb = match lot.status {
                    LotStatus::Occupied { .. } => [0x38, 0xd8, 0x48],
                    LotStatus::Vacant => [0xe0, 0xb8, 0x30],
                    LotStatus::Community { .. } => continue,
                };
                draw_status_pip(
                    canvas,
                    [
                        origin[0].saturating_add(lot.anchor[0]),
                        origin[1].saturating_add(lot.anchor[1]).saturating_sub(4),
                    ],
                    map_clip,
                    marker_rgb,
                );
            }
        }

        // 8. Active community filter animated 3-frame badges (0x55d5ac..0x55d735,
        //    0x54cd4c..0x54cd89, 0x56bdad..0x56bdf7, 0x566f93..0x566fd0,
        //    0x5550da..0x555119).
        if let Some(filter) = options.active_filter
            && self.kind.supports_filter(filter)
            && let Some(strip) = self.filter_badges.get(&filter)
        {
            let cell_w = strip.width / 3;
            let cell_idx = filter_badge_cell(options.filter_frame);
            if cell_w > 0 && strip.height > 0 {
                let src_x = cell_idx * cell_w;
                for lot in &self.lots {
                    if !self.kind.lot_accepts_filter_badge(lot) {
                        continue;
                    }
                    if lot.filter_mask & filter.bit() == 0 {
                        continue;
                    }
                    let [dx, dy] = self.kind.filter_badge_offset(lot.id);
                    let bx = origin[0].saturating_add(lot.anchor[0]).saturating_add(dx);
                    let by = origin[1].saturating_add(lot.anchor[1]).saturating_add(dy);
                    // Native filter badge blits pass a null clip (e.g. 0x56bec5),
                    // allowing badges on edge lots to extend into the outer frame.
                    blit_subrect_to_canvas(
                        canvas,
                        strip,
                        [src_x, 0, cell_w, strip.height],
                        [bx, by],
                        full_clip,
                    );
                }
            }
        }
    }
}
