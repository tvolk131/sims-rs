//! Loading a neighborhood map, and where the map and its lots sit on screen.

use super::*;

impl NeighborhoodMap {
    /// Loads a neighborhood map screen for neighborhood `1..=8` (`UserData` or
    /// `UserData2`..=`UserData8`) from a Complete Collection install.
    pub fn load(
        install: &Install,
        neighborhood: u8,
        kind: NeighborhoodKind,
        non_us: bool,
    ) -> Result<Self> {
        if !(1..=8).contains(&neighborhood) {
            return Err(Error::new(format!(
                "neighborhood index {neighborhood} out of range 1..=8"
            )));
        }
        let user_dir_name = if neighborhood == 1 {
            "UserData".to_string()
        } else {
            format!("UserData{neighborhood}")
        };
        let user_dir = install.file(&user_dir_name)?;
        Self::load_from_dir(install, &user_dir, neighborhood, kind, non_us)
    }

    /// Loads a neighborhood map screen from an explicit `UserData`-style
    /// directory (useful for tests against `TemplateUserData` or custom saves).
    pub fn load_from_dir(
        install: &Install,
        user_dir: &Path,
        neighborhood: u8,
        kind: NeighborhoodKind,
        non_us: bool,
    ) -> Result<Self> {
        let ui = UiGraphics::open(install)?;
        let load_ui_opt = |id: i32| -> Option<Surface565> {
            ui.bitmap(id, US_ENGLISH)
                .ok()
                .flatten()
                .map(|img| Surface565::from_bitmap(&img))
        };

        let local_art = load_local_map_artwork(install, user_dir, kind);
        let (backdrop, waves, vacation_port, vacation_trees, opaque_overlays) =
            if let Some(local) = local_art {
                (
                    local.backdrop,
                    local.waves,
                    local.vacation_port,
                    local.vacation_trees,
                    true,
                )
            } else {
                let backdrop = ui
                    .bitmap(kind.backdrop_id(non_us), US_ENGLISH)?
                    .map(|img| Surface565::from_bitmap(&img))
                    .ok_or_else(|| {
                        Error::new(format!(
                            "missing neighborhood backdrop resource {}",
                            kind.backdrop_id(non_us)
                        ))
                    })?;
                // Missing or unreadable bundled wave slots stay `None` and are
                // skipped at draw time rather than aborting map load (0x56bb7a).
                let waves = kind
                    .wave_ids(non_us)
                    .iter()
                    .map(|&wave_id| load_ui_opt(wave_id))
                    .collect();
                let (port, trees) = if kind == NeighborhoodKind::Vacation {
                    (
                        load_ui_opt(res::VACATION_PORT),
                        load_ui_opt(res::VACATION_TREES),
                    )
                } else {
                    (None, None)
                };
                (backdrop, waves, port, trees, false)
            };
        let large_frame = load_ui_opt(kind.large_frame_id());
        let vacation_logo = load_ui_opt(res::VACATION_LOGO);
        let vacation_no_vacancy = if kind == NeighborhoodKind::Vacation {
            load_ui_opt(res::VACATION_NO_VACANCY)
        } else {
            None
        };

        let mut filter_badges = BTreeMap::new();
        for filter in CommunityFilter::ALL {
            if kind.supports_filter(filter)
                && let Some(surf) = load_ui_opt(filter.badge_id())
            {
                filter_badges.insert(filter, surf);
            }
        }

        let locations = load_lot_locations(install, user_dir);
        let zoning_table = load_lot_zoning(install, user_dir);
        let occupancy = load_family_occupancy(install, user_dir);

        // 0x557122..0x557128: Unleashed walks LotZoning in file order and stops
        // at the first entry whose signed 32-bit lot ID exceeds 80 (0x50).
        let lot_ids: Vec<u16> = match kind.fixed_lot_order() {
            Some(fixed) => fixed.to_vec(),
            None => zoning_table
                .rows
                .iter()
                .take_while(|&&(id, _)| id <= 80)
                .filter_map(|&(id, _)| u16::try_from(id).ok())
                .collect(),
        };

        let houses_dir = resolve_child(install, user_dir, "Houses");

        let badge_sprite = if kind == NeighborhoodKind::Vacation {
            vacation_no_vacancy.as_ref()
        } else {
            vacation_logo.as_ref()
        };

        let mut lots = Vec::with_capacity(lot_ids.len());
        if let Some(houses_dir) = houses_dir {
            for lot_id in lot_ids {
                // 0x4e20a9..0x4e257c: dispatch by lot ID across STR# 1/2/3/4/5/7,
                // defaulting to [0, 0] when the table or row is absent.
                let anchor = locations.anchor_for(lot_id, kind.uses_half_scale());
                let house_name = format!("House{lot_id:02}.iff");
                let Some(house_path) = resolve_child(install, &houses_dir, &house_name) else {
                    continue;
                };
                // 0x4e1e04..0x4e1e0f: an unreadable or invalid HouseNN.iff exits
                // only this lot's load and lets the map continue with remaining lots.
                let Some(iff) = open_iff(&house_path) else {
                    continue;
                };

                // 0x427f21 / 0x464e6d / 0x4e1e58..0x4e1e62: SIMI 1 is required
                // for a lot to load; missing or unreadable SIMI 1 skips the lot.
                let Some(filter_mask) = read_lot_filter_mask(&iff) else {
                    continue;
                };
                let Ok(Some(BuiltLotCells {
                    metrics,
                    normal,
                    roofs_off,
                    vacation_badged,
                })) = build_lot_cells(&iff, kind.uses_half_scale(), badge_sprite)
                else {
                    continue;
                };
                let zoning = if lot_id == 0 {
                    // 0x42b9e3..0x42b9ee: GetLotZoning(0) always returns
                    // Residential (1), overriding any `0, community` row.
                    LotZoning::Residential
                } else {
                    zoning_table
                        .first_zone
                        .get(&i32::from(lot_id))
                        .copied()
                        .unwrap_or(match kind {
                            NeighborhoodKind::Classic => LotZoning::Residential,
                            NeighborhoodKind::Downtown
                            | NeighborhoodKind::Vacation
                            | NeighborhoodKind::StudioTown => LotZoning::Community,
                            NeighborhoodKind::MagicTown => {
                                if lot_id <= 92 {
                                    LotZoning::Residential
                                } else {
                                    LotZoning::Community
                                }
                            }
                            NeighborhoodKind::Unleashed => LotZoning::Unknown,
                        })
                };
                let status = resolve_lot_status(lot_id, kind, zoning, &occupancy);
                let has_primary_vacation_stay = occupancy.has_primary_vacation_stay(lot_id);
                let has_vacation_occupancy = occupancy.has_vacation_occupancy(lot_id);
                let cell_origin =
                    compute_cell_origin(anchor, metrics, [normal.width, normal.height]);

                let backdrop_size = [backdrop.width as u32, backdrop.height as u32];
                lots.push(MapLot {
                    id: lot_id,
                    anchor,
                    metrics,
                    cell_origin,
                    zoning,
                    status,
                    has_primary_vacation_stay,
                    has_vacation_occupancy,
                    filter_mask,
                    normal,
                    roofs_off,
                    vacation_badged,
                    backdrop_size,
                });
            }
        }

        Ok(Self {
            kind,
            neighborhood,
            non_us,
            backdrop,
            large_frame,
            waves,
            opaque_overlays,
            vacation_port,
            vacation_trees,
            vacation_logo,
            vacation_no_vacancy,
            filter_badges,
            lots,
        })
    }

    /// Returns metadata for a specific lot by ID.
    pub fn lot(&self, id: u16) -> Option<&MapLot> {
        self.lots.iter().find(|lot| lot.id == id)
    }

    /// Renders the neighborhood map screen into a freshly allocated [`Canvas`].
    ///
    /// Returns an empty `0×0` canvas if `options.viewport` overflows or exceeds
    /// [`MAX_SURFACE_PIXELS`]; use [`Self::try_render`] to receive an error.
    pub fn render(&self, options: &RenderOptions) -> Canvas {
        self.try_render(options)
            .unwrap_or_else(|_| Canvas::new(0, 0, [0, 0, 0]))
    }

    /// Fallible counterpart to [`Self::render`] that validates viewport size
    /// against [`MAX_SURFACE_PIXELS`] before allocating a [`Canvas`].
    pub fn try_render(&self, options: &RenderOptions) -> Result<Canvas> {
        let w = options.viewport[0] as usize;
        let h = options.viewport[1] as usize;
        if w.checked_mul(h).is_none_or(|n| n > MAX_SURFACE_PIXELS) {
            return Err(Error::new(format!(
                "viewport {}×{} exceeds maximum {} pixels",
                options.viewport[0], options.viewport[1], MAX_SURFACE_PIXELS
            )));
        }
        let mut canvas = Canvas::new(w, h, [0, 0, 0]);
        self.render_into(&mut canvas, options);
        Ok(canvas)
    }

    /// Top-left map origin in `viewport` using this map's decoded backdrop
    /// dimensions (`0x568fa7..0x568fe6`). Matches [`map_origin`] for standard
    /// `800×600` backdrops.
    pub fn map_origin_for(&self, viewport: [u32; 2]) -> [i32; 2] {
        map_origin_for_backdrop(
            viewport,
            [self.backdrop.width as u32, self.backdrop.height as u32],
        )
    }

    /// Screen-space bounding rectangle `[left, top, right, bottom]` of `lot`
    /// inside `viewport`, using this map's backdrop-derived origin.
    pub fn lot_screen_rect(&self, lot: &MapLot, viewport: [u32; 2]) -> [i32; 4] {
        lot.screen_rect_at(self.map_origin_for(viewport))
    }

    /// Lot clip rectangle (`[ox, oy, ox + 800, oy + 600]` clamped to `viewport`),
    /// matching native `cWinLot` clip initialization at `0x5571e4..0x557201`
    /// and `0x56928b..0x56929a`: always `800×600` from the centered backdrop origin.
    pub(super) fn lot_clip_for(&self, viewport: [u32; 2]) -> [i32; 4] {
        let [ox, oy] = self.map_origin_for(viewport);
        let vw = viewport[0].min(i32::MAX as u32) as i32;
        let vh = viewport[1].min(i32::MAX as u32) as i32;
        [
            ox,
            oy,
            ox.saturating_add(MAP_WIDTH as i32).min(vw),
            oy.saturating_add(MAP_HEIGHT as i32).min(vh),
        ]
    }

    /// Centered backdrop clip rectangle (`[ox, oy, ox + bw, oy + bh]` clamped
    /// to `viewport`), matching native backdrop/wave destination bounds
    /// (`0x55f95f..0x55f98a`).
    pub(super) fn backdrop_clip_for(&self, viewport: [u32; 2]) -> [i32; 4] {
        let [ox, oy] = self.map_origin_for(viewport);
        let bw = self.backdrop.width.min(i32::MAX as usize) as i32;
        let bh = self.backdrop.height.min(i32::MAX as usize) as i32;
        let vw = viewport[0].min(i32::MAX as u32) as i32;
        let vh = viewport[1].min(i32::MAX as u32) as i32;
        [
            ox,
            oy,
            ox.saturating_add(bw).min(vw),
            oy.saturating_add(bh).min(vh),
        ]
    }

    /// Resolves the active water wave surface for `frame_idx`, matching each
    /// neighborhood's native wave playback logic:
    /// - **Classic (`0x55f8fe..0x55f92f`)**: 4-step cycle where step `0` skips
    ///   the wave blit (backdrop only) and steps `1..=3` draw wave slots `0..=2`.
    /// - **Downtown (`0x54caf5`) & Vacation (`0x56baa5`)**: 10-step ping-pong
    ///   over slots `0..=4` (`0,1,2,3,4,4,3,2,1,0`); slot `5` is never selected.
    /// - **Unleashed (`0x557066`, `0x557e87`)**: cycles through slots `0..len`
    ///   and skips widget updates when a slot is missing, keeping the most
    ///   recently loaded wave visible.
    /// - **Magic Town (`0x542553`, `0x554ff6`)**: direct modulo indexing over
    ///   `self.waves`, drawing nothing if the slot is empty.
    pub(super) fn wave_for_frame(&self, frame_idx: usize) -> Option<&Surface565> {
        let len = self.waves.len();
        if len == 0 {
            return None;
        }
        match self.kind {
            NeighborhoodKind::Classic => {
                let step = frame_idx % 4;
                if step == 0 {
                    None
                } else {
                    self.waves.get(step - 1).and_then(Option::as_ref)
                }
            }
            NeighborhoodKind::Downtown | NeighborhoodKind::Vacation => {
                let step = frame_idx % 10;
                let slot = if step < 5 { step } else { 9 - step };
                self.waves.get(slot).and_then(Option::as_ref)
            }
            NeighborhoodKind::Unleashed => {
                let start = frame_idx.saturating_sub(len - 1);
                for step in (start..=frame_idx).rev() {
                    if let Some(wave) = &self.waves[step % len] {
                        return Some(wave);
                    }
                }
                None
            }
            _ => self.waves[frame_idx % len].as_ref(),
        }
    }
}

/// Computes the centered top-left origin for a backdrop of size `backdrop_size`
/// inside `viewport` (`0x568fa7..0x568fe6`).
pub fn map_origin_for_backdrop(viewport: [u32; 2], backdrop_size: [u32; 2]) -> [i32; 2] {
    let ox = if viewport[0] > backdrop_size[0] {
        ((viewport[0] - backdrop_size[0]) / 2) as i32
    } else {
        0
    };
    let oy = if viewport[1] > backdrop_size[1] {
        ((viewport[1] - backdrop_size[1]) / 2) as i32
    } else {
        0
    };
    [ox, oy]
}

/// Computes the top-left origin of the stock `800×600` map inside `viewport`
/// (`0x556db7..0x556ddc`): `[0, 0]` at `800×600`, `[112, 84]` at `1024×768`.
pub fn map_origin(viewport: [u32; 2]) -> [i32; 2] {
    map_origin_for_backdrop(viewport, [MAP_WIDTH, MAP_HEIGHT])
}

/// Computes the map clip rectangle `[left, top, right, bottom]` inside
/// `viewport`, matching `cWinLot + 0x230..0x240` (`0x5571e4..0x557201`).
pub fn map_clip_rect(viewport: [u32; 2]) -> [i32; 4] {
    let [ox, oy] = map_origin(viewport);
    let vw = i32::try_from(viewport[0]).unwrap_or(i32::MAX);
    let vh = i32::try_from(viewport[1]).unwrap_or(i32::MAX);
    [
        ox.clamp(0, vw),
        oy.clamp(0, vh),
        ox.saturating_add(MAP_WIDTH as i32).clamp(0, vw),
        oy.saturating_add(MAP_HEIGHT as i32).clamp(0, vh),
    ]
}

/// Maps the 6-step badge animation counter to one of the 3 horizontal sprite
/// cells (`0x55d6c1..0x55d735`): `0,5 -> 0`, `1,4 -> 1`, `2,3 -> 2`.
pub fn filter_badge_cell(step: usize) -> usize {
    match step % 6 {
        0 | 5 => 0,
        1 | 4 => 1,
        _ => 2,
    }
}

/// Computes the lot cell's top-left corner in `800×600` map coordinates
/// (`0x5571ab..0x5571d9`, `0x54e9ec..0x54ea79`).
pub fn compute_cell_origin(
    anchor: [i32; 2],
    metrics: ThmbMetrics,
    cell_size: [usize; 2],
) -> [i32; 2] {
    let pos_x = anchor[0].saturating_add(metrics.dx_extra.min(0));
    let pos_y = anchor[1].saturating_add(metrics.dy_extra.min(0));
    if metrics.anchor_x == THMB_CENTER_SENTINEL {
        let half_w = i32::try_from(cell_size[0]).unwrap_or(i32::MAX) / 2;
        let half_h = i32::try_from(cell_size[1]).unwrap_or(i32::MAX) / 2;
        [pos_x.saturating_sub(half_w), pos_y.saturating_sub(half_h)]
    } else {
        [
            pos_x.saturating_sub(metrics.anchor_x),
            pos_y
                .saturating_sub(metrics.anchor_y)
                .saturating_sub(metrics.anchor_y_extra),
        ]
    }
}
