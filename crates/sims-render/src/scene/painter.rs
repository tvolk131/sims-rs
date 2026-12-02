//! Making a painter, flushing its draw commands, and the corners and lamps it
//! reads.

use super::*;

impl<'a> Painter<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        world: &'a World,
        lot: &'a Lot,
        assets: &'a mut Assets,
        camera: &'a Camera,
        viewport: (u32, u32),
        preview: Option<(u16, u16)>,
        options: RenderOptions,
        canvas: &'a mut Canvas,
        pass: Pass,
        grass: Option<&'a Grass>,
        held: BTreeSet<u16>,
        band_override: Option<usize>,
    ) -> Self {
        let clip_bottom = (viewport.1 as usize).min(canvas.height) as i32;
        Painter {
            pass,
            held,
            preview_overrides: buy_preview_overrides(world, preview),
            clip_bottom,
            options,
            world,
            lot,
            camera,
            assets,
            canvas,
            grass,
            depth: Depth::new(camera),
            stats: Stats::default(),
            band_override,
            commands: Vec::with_capacity(512),
            object_scratch: Vec::new(),
            highlights: &NO_HIGHLIGHTS,
            person_attach: BTreeMap::new(),
            listed: BTreeMap::new(),
            row_blits: Vec::new(),
            row_colors: wall_rows::Colors::default(),
            row_buffer: RowBuffer::Skip,
        }
    }

    pub(super) fn flush_commands(&mut self) {
        if self.commands.is_empty() {
            return;
        }
        if self.canvas.width == 0 || self.canvas.height == 0 {
            self.commands.clear();
            return;
        }
        let assets: &Assets = self.assets;
        let pools = assets.pools();
        let mut resolved = Vec::with_capacity(self.commands.len());
        for cmd in self.commands.drain(..) {
            let kind = match cmd.kind {
                DrawCmdKind::GrassTile {
                    view,
                    heights,
                    shades,
                    colors,
                    left,
                    bottom,
                    zoom,
                    depth,
                    depth_clamped,
                    clip_bottom,
                } => ResolvedCmdKind::GrassTile {
                    view,
                    heights,
                    shades,
                    colors,
                    left,
                    bottom,
                    zoom,
                    depth,
                    depth_clamped,
                    clip_bottom,
                },
                DrawCmdKind::TerrainGrid {
                    left,
                    y_left,
                    y_top,
                    y_right,
                    half_w,
                    step,
                    mask,
                    clip_bottom,
                } => ResolvedCmdKind::TerrainGrid {
                    left,
                    y_left,
                    y_top,
                    y_right,
                    half_w,
                    step,
                    mask,
                    clip_bottom,
                },
                DrawCmdKind::RowDepthSprite {
                    sprite,
                    at,
                    columns,
                    sub_rect,
                    clip_bottom,
                    light,
                    depth,
                } => {
                    let Some((image, spans)) = sprite.resolve(assets) else {
                        continue;
                    };
                    ResolvedCmdKind::RowDepthSprite {
                        image,
                        spans,
                        at,
                        columns,
                        sub_rect,
                        clip_bottom,
                        light,
                        depth,
                    }
                }
                DrawCmdKind::WaterOverlay {
                    sprite,
                    at,
                    clip_bottom,
                    light,
                    water_base,
                    first_row,
                } => {
                    let Some((image, spans)) = sprite.resolve(assets) else {
                        continue;
                    };
                    ResolvedCmdKind::WaterOverlay {
                        image,
                        spans,
                        at,
                        clip_bottom,
                        light,
                        water_base,
                        first_row,
                    }
                }
                DrawCmdKind::ShadowMask {
                    zoom,
                    code,
                    at,
                    strength,
                    base_d,
                    first_row,
                } => {
                    let Some(mask) = assets.shadow_mask_cached(zoom, code) else {
                        continue;
                    };
                    ResolvedCmdKind::ShadowMask {
                        mask,
                        at,
                        strength,
                        base_d,
                        first_row,
                    }
                }
                DrawCmdKind::MaskedWall {
                    pattern,
                    mask,
                    at,
                    columns,
                    light,
                    depth,
                } => {
                    let (Some((pat, pat_spans)), Some((msk, mask_spans))) =
                        (pattern.resolve(assets), mask.resolve(assets))
                    else {
                        continue;
                    };
                    let light = match light {
                        WallLight::Flat(plain) => ResolvedWallLight::Flat(plain),
                        WallLight::WallPools {
                            base,
                            zoom,
                            along_y,
                            rise,
                            lamps,
                        } => {
                            let resolved_pools = lamps.map(|item| {
                                let (along, dist) = item?;
                                pools?.wall_ref(along_y, zoom, along, dist)
                            });
                            ResolvedWallLight::WallPools {
                                base,
                                rise,
                                pools: resolved_pools,
                            }
                        }
                    };
                    ResolvedCmdKind::MaskedWall {
                        pattern: pat,
                        pat_spans,
                        mask: msk,
                        mask_spans,
                        at,
                        columns,
                        light,
                        depth,
                    }
                }
                DrawCmdKind::WallLeftovers { pixels, depth } => {
                    ResolvedCmdKind::WallLeftovers { pixels, depth }
                }
                DrawCmdKind::DepthSprite {
                    sprite,
                    at,
                    flip,
                    slack,
                    columns,
                    pen,
                    shading,
                    depth,
                } => {
                    let Some((image, spans)) = sprite.resolve(assets) else {
                        continue;
                    };
                    ResolvedCmdKind::DepthSprite {
                        image,
                        spans,
                        at,
                        flip,
                        slack,
                        columns,
                        pen,
                        shading,
                        depth,
                    }
                }
                DrawCmdKind::LegacyColorSprite {
                    sprite,
                    at,
                    flip,
                    pen,
                    shading,
                } => {
                    let Some((image, _)) = sprite.resolve(assets) else {
                        continue;
                    };
                    ResolvedCmdKind::LegacyColorSprite {
                        image,
                        at,
                        flip,
                        pen,
                        shading,
                    }
                }
            };
            resolved.push(ResolvedCmd {
                y0: cmd.y0,
                y1: cmd.y1,
                kind,
            });
        }
        if resolved.is_empty() {
            return;
        }
        let num_bands = self
            .band_override
            .map(|b| b.clamp(1, MAX_BAND_WORKERS))
            .unwrap_or_else(|| {
                default_band_count(self.canvas.width, self.canvas.height, resolved.len())
            });
        let depth_table = &self.depth;
        let grass = self.grass;
        let mut bands = self.canvas.split_bands(num_bands);
        if bands.len() <= 1 {
            if let Some(band) = bands.first_mut() {
                rasterize_band(band, &resolved, depth_table, pools, grass);
            }
        } else if let Some(pool) = band_pool() {
            let cmds = &resolved;
            pool.install(|| {
                bands.par_iter_mut().for_each(|band| {
                    rasterize_band(band, cmds, depth_table, pools, grass);
                });
            });
        } else {
            for band in &mut bands {
                rasterize_band(band, &resolved, depth_table, pools, grass);
            }
        }
        self.canvas.rasterize_partial_tail_row(|band| {
            rasterize_band(band, &resolved, depth_table, pools, grass);
        });
    }

    /// The elevation of a lot corner in near-zoom pixels: 16 per terrain
    /// step.
    pub(super) fn corner_elevation(&self, [cx, cy]: [i32; 2]) -> i32 {
        // A tile's four heights are its corners (0, 1), (0, 0), (1, 0) and
        // (1, 1), in that order (`legacy/crates/sims-render/src/walls.rs`).
        let last = self.lot.size as i32 - 1;
        let (tx, ty) = (cx.clamp(0, last), cy.clamp(0, last));
        let h = self.lot.heights[Lot::cell(tx as usize, ty as usize)];
        let corner = match (cx - tx, cy - ty) {
            (0, 1) => 0,
            (0, 0) => 1,
            (1, 0) => 2,
            _ => 3,
        };
        i32::from(h[corner]) * 16
    }

    /// The lamps whose pools reach tile (`x`, `y`) of a level, as view
    /// offsets from the lamp to the tile: those of the tile's record
    /// within the pool map's reach each way (0x4c8049).
    pub(super) fn lamps_at(
        lot: &Lot,
        camera: &Camera,
        level: usize,
        tile: [i32; 2],
    ) -> [Option<[i32; 2]>; 2] {
        Self::lamps_at_filtered(lot, camera, level, tile, None)
    }

    /// Like [`Self::lamps_at`], optionally filtering each lamp by its source
    /// tile's room ID (`0x4af5bc..0x4af6b8`, `0x4af7c7..0x4af8d0`,
    /// `0x4afbbe..0x4afcc4` -> `0x4aec34` / `0x4899d5` / `0x4aeca9`).
    pub(super) fn lamps_at_filtered(
        lot: &Lot,
        camera: &Camera,
        level: usize,
        [x, y]: [i32; 2],
        room_filter: Option<i16>,
    ) -> [Option<[i32; 2]>; 2] {
        let record = usize::try_from(x)
            .ok()
            .zip(usize::try_from(y).ok())
            .and_then(|(x, y)| lot.lamps[level].get(Lot::cell(x, y)).copied())
            .unwrap_or_default();
        let rooms = room_filter.and_then(|_| lot.levels.get(level)?.rooms.as_deref());
        let mut out = [None; 2];
        let mut count = 0;
        for lamp in record.0.into_iter().flatten() {
            let offset = lamp.map(i32::from);
            if !offset.iter().all(|n| n.abs() <= pools::REACH) {
                continue;
            }
            if let (Some(target_room), Some(rooms)) = (room_filter, rooms) {
                let lx = x - offset[0];
                let ly = y - offset[1];
                if !lot.contains(lx, ly) {
                    continue;
                }
                let lamp_room = rooms[Lot::cell(lx as usize, ly as usize)];
                if lamp_room != target_room {
                    continue;
                }
            }
            out[count] = Some(rotate_direction(camera.rotation, offset));
            count += 1;
        }
        out
    }

    /// Returns `(along, dist)` lamp table keys for a straight wall face along
    /// view y (`along_y`) or x from the lamps marked on lot tile `[x, y]`.
    pub(super) fn wall_lamp_coords(
        lot: &Lot,
        camera: &Camera,
        pools: Option<&Pools>,
        level: usize,
        along_y: bool,
        [x, y]: [i32; 2],
    ) -> [Option<(i32, usize)>; 2] {
        let Some(pools) = pools else {
            return [None, None];
        };
        let Some(record) = usize::try_from(x)
            .ok()
            .zip(usize::try_from(y).ok())
            .and_then(|(x, y)| lot.lamps[level].get(Lot::cell(x, y)).copied())
        else {
            return [None, None];
        };
        let zoom = camera.zoom.index();
        let mut out = [None, None];
        let mut count = 0;
        for lamp in record.0.into_iter().flatten() {
            let offset = rotate_direction(camera.rotation, lamp.map(i32::from));
            if let Some((along, dist)) = pools::wall_lamp(along_y, offset)
                && pools.wall_ref(along_y, zoom, along, dist).is_some()
            {
                out[count] = Some((along, dist));
                count += 1;
            }
        }
        out
    }

    /// Rotates a lot corner (0 to 64) into the view.
    pub(super) fn rotate_corner(&self, [x, y]: [i32; 2]) -> [i32; 2] {
        let m = lot::FULL as i32;
        match self.camera.rotation & 3 {
            1 => [m - y, x],
            2 => [m - x, m - y],
            3 => [y, m - x],
            _ => [x, y],
        }
    }

    /// Rotates a lot direction into the view.
    pub(super) fn rotate_direction(&self, direction: [i32; 2]) -> [i32; 2] {
        rotate_direction(self.camera.rotation, direction)
    }

    /// The screen point of a lot corner on a level, at its terrain height.
    pub(super) fn corner_screen(&self, corner: [i32; 2], level: i32) -> [i32; 2] {
        let view = self.rotate_corner(corner);
        self.camera.project_fine(
            [view[0] * 16, view[1] * 16],
            level,
            self.corner_elevation(corner),
        )
    }
}
