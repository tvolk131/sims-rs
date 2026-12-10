//! Painting floors, pools, water, shadows, terrain and grass.

use super::*;

impl<'a> Painter<'a> {
    pub(super) fn floors(&mut self, level: i32) {
        let size = self.lot.size as i32;
        if size <= 0 {
            return;
        }
        let inner = 1..size - 1;
        // Buy (`2`) and Build (`1`) modes draw the dotted black lot placement
        // grid over unfloored buildable terrain (`0x4ce44f` → `0x4c4222`,
        // `0x4c42f0`, `0x4c3ba4`, `0x4c3c23`, `0x4c37f2`).
        let show_grid =
            level == 1 && matches!(self.world.globals.get(19).copied().unwrap_or(0), 1 | 2);
        let index = (level - 1) as usize;
        let zoom = self.camera.zoom.index();
        // Constant rotation-indexed top corner offset (the corner with minimum
        // rotated `v[0] + v[1]` is strictly invariant across all tiles).
        let top_offset = match self.camera.rotation & 3 {
            1 => [0, 1],
            2 => [1, 1],
            3 => [1, 0],
            _ => [0, 0],
        };
        let wide = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
        let canvas_w_wide = wide(self.canvas.width);
        let canvas_h_wide = wide(self.canvas.height);

        // Native `0x4ad4bd` -> `0x4aee4c` walks tiles back-to-front in
        // view-diagonal (`vx + vy`) strip order, drawing each level-1 tile's
        // ground (`0x4af029..0x4af1c0`, `0x49cecc`, writing columns/blades
        // unconditionally at `0x49da21` / `0x49d902`) immediately before its
        // own floor (`0x4af43c..0x4b0000`) and water overlay (`0x4b0005..
        // 0x4b010c`). Interleaving ground and floors per tile lets blades on
        // a nearer grass tile overlap the front edges of floor tiles behind it.
        let [a0, b0] = self.camera.rotate_tile([0, 0]);
        let [a1, b1] = self.camera.rotate_tile([size - 1, size - 1]);
        let (vx_min, vx_max) = (a0.min(a1), a0.max(a1));
        let (vy_min, vy_max) = (b0.min(b1), b0.max(b1));
        for diag in (vx_min + vy_min)..=(vx_max + vy_max) {
            let vx_start = (diag - vy_max).max(vx_min);
            let vx_end = (diag - vy_min).min(vx_max);
            for vx in vx_start..=vx_end {
                let vy = diag - vx;
                let [x, y] = self.camera.unrotate_tile([vx, vy]);
                if level == 1 && inner.contains(&x) && inner.contains(&y) {
                    if ground_shows(self.lot, [x, y]) {
                        self.terrain([x, y]);
                    }
                    if show_grid {
                        self.terrain_grid([x, y]);
                    }
                }
                let cell = Lot::cell(x as usize, y as usize);
                let floor = self.lot.levels[index].floors[cell];
                let top = [x + top_offset[0], y + top_offset[1]];
                let p = self.corner_screen(top, level);
                let (view, height) = (self.rotate_corner(top), self.corner_elevation(top) / 16);
                if floor == 0 {
                    if level == 1 {
                        self.water([x, y], view, height, p);
                    }
                    continue;
                }
                let wall = self.lot.levels[index].walls[cell];
                // Native `0x4af4e7` (`segments & 0x10`) and `0x4afae4`
                // (`segments & 0x20`) split any floored tile with a diagonal
                // wall into two halves, falling back to `[floor, floor]` when
                // both `split_floors` are 0 (`0x4af50b..0x4af518`,
                // `0x4afb08..0x4afb13`), so each half samples its own room
                // light and filters lamp pools by room (`0x4af5bc..0x4af6b8`).
                // Only the diagonal decides: a tile whose segments byte is 0
                // (`0x4af4a7`) or holds no diagonal (`0x4afae4..0x4afaef`)
                // takes the whole-tile path `0x4aff8d`, even with floor
                // `SPLIT_FLOOR`, whose sprite lookup (`0x4c6383`) finds none.
                // The diagonal tests read the view record (0x4af4d5 ->
                // 0x467690), which keeps an ascending wall at rotations 1
                // to 3 only when it is the cell's sole segment
                // (`lot::view_segments`, 0x53be39..0x53be4b). With one
                // diagonal it is the lot's own, turned, so the halves stay
                // the lot frame's.
                let record = lot::view_segments(wall.segments, self.camera.rotation);
                let split = record & (lot::ASCENDING | lot::DESCENDING) != 0;
                let halves = if split {
                    let [a, b] = wall.split_floors();
                    if a == 0 && b == 0 {
                        let id = floor_for_rotation(
                            floor,
                            level,
                            self.camera.rotation,
                            self.lot.floor_rotation,
                        );
                        [Some(id), Some(id)]
                    } else {
                        [a, b].map(|id| (id != 0).then_some(id))
                    }
                } else {
                    [
                        Some(floor_for_rotation(
                            floor,
                            level,
                            self.camera.rotation,
                            self.lot.floor_rotation,
                        )),
                        None,
                    ]
                };
                let half_inside = |half: usize| {
                    if wall.segments & lot::DESCENDING != 0 {
                        if half == 0 { [4, 4] } else { [12, 12] }
                    } else if half == 0 {
                        [4, 12]
                    } else {
                        [12, 4]
                    }
                };
                // Native `0x467297..0x4672cb` aliases a missing secondary room
                // (`>= 0xfffb` / `None`) to the primary room and disables
                // split lamp filtering when only one half has a valid room.
                let split_rooms = split.then(|| {
                    let i0 = half_inside(0);
                    let i1 = half_inside(1);
                    let r0 = self.lot.room_at(
                        index,
                        [x * 16 + i0[0], y * 16 + i0[1]],
                        self.camera.rotation,
                    );
                    let r1 = self.lot.room_at(
                        index,
                        [x * 16 + i1[0], y * 16 + i1[1]],
                        self.camera.rotation,
                    );
                    match (r0, r1) {
                        (Some(a), None) => (Some(a), Some(a)),
                        (None, Some(b)) => (Some(b), Some(b)),
                        other => other,
                    }
                });
                for (half, id) in halves.into_iter().enumerate() {
                    let Some(id) = id.filter(|&id| id != 0) else {
                        continue;
                    };
                    let Some((image, pools)) = self.assets.floor_with_pools(id, zoom) else {
                        continue;
                    };
                    let img_w = image.width;
                    let img_h = image.height;
                    let has_pools = pools.is_some();
                    let at = [p[0] - img_w as i32 / 2, p[1]];
                    let ax = i64::from(at[0]);
                    let ay = i64::from(at[1]);
                    if ax.saturating_add(wide(img_w)) <= 0
                        || ax >= canvas_w_wide
                        || ay.saturating_add(wide(img_h)) <= 0
                        || ay >= canvas_h_wide
                    {
                        self.stats.floors += 1;
                        continue;
                    }
                    let sub_rect = split
                        .then(|| split_half_rect(self.camera, img_w, img_h, wall.segments, half));
                    let (mut y0, mut y1, ay_clip) = clip_span(at[1], img_h, self.canvas.height);
                    if let Some([ix0, iy0, ix1, iy1]) = sub_rect {
                        if ix0 >= ix1 || iy0 >= iy1 {
                            self.stats.floors += 1;
                            continue;
                        }
                        let lim_y = canvas_h_wide;
                        y0 = y0.max(ay_clip.saturating_add(wide(iy0)).clamp(0, lim_y) as usize);
                        y1 = y1.min(ay_clip.saturating_add(wide(iy1)).clamp(0, lim_y) as usize);
                    }
                    if y0 >= y1 {
                        self.stats.floors += 1;
                        continue;
                    }
                    // A point inside the half, for its room's light. When one
                    // half's room was missing and aliased (`0x467297..0x4672cb`),
                    // take the aliased room's light byte directly.
                    let inside = if split { half_inside(half) } else { [8, 8] };
                    let half_room =
                        split_rooms.and_then(|(r0, r1)| if half == 0 { r0 } else { r1 });
                    let byte = half_room
                        .and_then(|r| self.lot.room_lights.get(&r).copied())
                        .unwrap_or_else(|| {
                            self.lot.light_at(
                                index,
                                [x * 16 + inside[0], y * 16 + inside[1]],
                                self.camera.rotation,
                            )
                        });
                    let room_filter = split_rooms.and_then(|(r0, r1)| {
                        (r0 != r1).then_some(if half == 0 { r0 } else { r1 })?
                    });
                    let lamps = if self.options.lighting {
                        Self::lamps_at_filtered(self.lot, self.camera, index, [x, y], room_filter)
                    } else {
                        [None; 2]
                    };
                    let (base_d, first_row) = self.depth.floor_base(view, height, level, at[1]);
                    let light = match (Light::drawn_byte(byte, self.lot.brightest()), has_pools) {
                        // A room in full light shows no pools (0x4c83d4).
                        (Some(base), true) if lamps.iter().any(Option::is_some) => {
                            let tile = self.camera.zoom.tile_width();
                            let origins = lamps.map(|lamp| lamp.map(|a| Pools::origin(tile, a)));
                            RowLight::FloorPools {
                                base,
                                zoom,
                                origins,
                                offset: [0, 0],
                            }
                        }
                        _ => RowLight::Flat(Light::from_byte(byte, self.lot.brightest())),
                    };
                    self.commands.push(DrawCmd {
                        y0,
                        y1,
                        kind: DrawCmdKind::RowDepthSprite {
                            sprite: SpriteRef::Floor(id, zoom),
                            at,
                            columns: None,
                            sub_rect,
                            clip_bottom: None,
                            light,
                            depth: RowDepthMode::Floor { base_d, first_row },
                        },
                    });
                    self.stats.floors += 1;
                }
                if level == 1 {
                    self.water([x, y], view, height, p);
                }
            }
        }
        // Pool coping (`0x4ae63b..0x4ae839`) and tile floor shadows
        // (`0x4ae9d3` -> `0x4b10c4`) draw after the ground+floor walk so
        // unconditional grass writes on nearer tiles never erase shadows or
        // pool coping on earlier tiles (the separate full-view `0x4b0c80`
        // pool-surface pass at `0x4a93c9` is not modeled independently).
        for x in 0..size {
            for y in 0..size {
                let top = [x + top_offset[0], y + top_offset[1]];
                let (view, height) = (self.rotate_corner(top), self.corner_elevation(top) / 16);
                if level == 1 {
                    self.pool([x, y], view, height);
                }
                self.shadow(level, [x, y], view, height);
            }
        }
    }

    /// Draws the swimming pool water/coping overlay and inner-corner coping
    /// patches for level-1 tile `[x, y]` (`Arry 9`, `0x4ae63b`–`0x4ae83e`,
    /// `SPR2 0x400..=0x43b` and floor `12` for mask `0x10`).
    fn pool(&mut self, [x, y]: [i32; 2], view: [i32; 2], height: i32) {
        let cell = Lot::cell(x as usize, y as usize);
        let raw = self.lot.pool[cell];
        if raw > 0x10 {
            return;
        }
        let zoom = self.camera.zoom.index();
        let rot_val = rotate_cardinal_mask(raw, self.camera.rotation);
        let tile_w = self
            .assets
            .floor(0, zoom)
            .map_or(self.camera.zoom.tile_width() as usize, |img| img.width);
        let at = shadow_origin(self.camera, self.lot, [x, y], 1, tile_w);
        // The pool takes the tile's light (0x4ada8b..0x4adaa9).
        let byte = self.lot.light_at(
            0,
            view_tile_centre([x, y], self.camera.rotation),
            self.camera.rotation,
        );
        let lamps = if self.options.lighting {
            Self::lamps_at(self.lot, self.camera, 0, [x, y])
        } else {
            [None; 2]
        };
        let tile_px = self.camera.zoom.tile_width();
        let brightest = self.lot.brightest();
        let (base_d, first_row) = self.depth.floor_base(view, height, 1, at[1]);
        let clip_bottom = self.clip_bottom;
        let max_h = self.canvas.height.min(clip_bottom.max(0) as usize);
        let (main_sprite, main_dims, main_has_pools) = if rot_val < 0x10 {
            match self.assets.pool_tile_with_pools(rot_val, zoom) {
                Some((img, pools)) => (
                    Some(SpriteRef::PoolTile(rot_val, zoom)),
                    (img.width, img.height),
                    pools.is_some(),
                ),
                None => (None, (0, 0), false),
            }
        } else {
            match self.assets.floor_with_pools(12, zoom) {
                Some((img, pools)) => (
                    Some(SpriteRef::Floor(12, zoom)),
                    (img.width, img.height),
                    pools.is_some(),
                ),
                None => (None, (0, 0), false),
            }
        };
        if let Some(sprite) = main_sprite {
            let (x0, x1, _) = clip_span(at[0], main_dims.0, self.canvas.width);
            let (y0, y1, _) = clip_span(at[1], main_dims.1, max_h);
            if x0 < x1 && y0 < y1 {
                let light = match (Light::drawn_byte(byte, brightest), main_has_pools) {
                    (Some(base), true) if lamps.iter().any(Option::is_some) => {
                        let origins = lamps.map(|lamp| lamp.map(|a| Pools::origin(tile_px, a)));
                        RowLight::FloorPools {
                            base,
                            zoom,
                            origins,
                            offset: [0, 0],
                        }
                    }
                    _ => RowLight::Flat(Light::from_byte(byte, brightest)),
                };
                self.commands.push(DrawCmd {
                    y0,
                    y1,
                    kind: DrawCmdKind::RowDepthSprite {
                        sprite,
                        at,
                        columns: None,
                        sub_rect: None,
                        clip_bottom: Some(clip_bottom),
                        light,
                        depth: RowDepthMode::Floor { base_d, first_row },
                    },
                });
            }
        }
        // Inner-corner coping patches (`0x4ae710`–`0x4ae83e` -> `0x461e39`):
        // depth bias -1 relative to the pool tile (`0x4ae744: push -1`), with
        // `first_row` anchored at `at[1]` before adding `frame.y`
        // (`0x4c8345`–`0x4c8351`).
        let corner_bits = pool_inner_corners(self.lot, x, y, self.camera.rotation);
        if corner_bits == 0 {
            return;
        }
        let corner_base = base_d.saturating_sub(1);
        for ci in 0..4u8 {
            if (corner_bits & (1 << ci)) == 0 {
                continue;
            }
            let Some((image, offset, pools)) = self.assets.pool_corner_with_pools(ci, zoom) else {
                continue;
            };
            let img_w = image.width;
            let img_h = image.height;
            let has_pools = pools.is_some();
            let cat = [
                at[0].saturating_add(offset[0]),
                at[1].saturating_add(offset[1]),
            ];
            let (x0, x1, _) = clip_span(cat[0], img_w, self.canvas.width);
            let (y0, y1, _) = clip_span(cat[1], img_h, max_h);
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let light = match (Light::drawn_byte(byte, brightest), has_pools) {
                (Some(base), true) if lamps.iter().any(Option::is_some) => {
                    let origins = lamps.map(|lamp| lamp.map(|a| Pools::origin(tile_px, a)));
                    RowLight::FloorPools {
                        base,
                        zoom,
                        origins,
                        offset,
                    }
                }
                _ => RowLight::Flat(Light::from_byte(byte, brightest)),
            };
            self.commands.push(DrawCmd {
                y0,
                y1,
                kind: DrawCmdKind::RowDepthSprite {
                    sprite: SpriteRef::PoolCorner(ci, zoom),
                    at: cat,
                    columns: None,
                    sub_rect: None,
                    clip_bottom: Some(clip_bottom),
                    light,
                    depth: RowDepthMode::Floor {
                        base_d: corner_base,
                        first_row,
                    },
                },
            });
        }
    }

    /// Draws the pond/natural water sprite overlay for inner level-1 tile
    /// `[x, y]` (`Arry 10`, `0x4af9d3`–`0x4b010c` → `0x4c1eea`–`0x4c2059` →
    /// `0x4c6594`, `GameData/floors.iff` `SPR2 0x800..=0x80f`, frame `2 - zoom`).
    fn water(&mut self, [x, y]: [i32; 2], view: [i32; 2], height: i32, top_screen: [i32; 2]) {
        let limit = self.lot.size as i32 - 1;
        if x < 1 || x >= limit || y < 1 || y >= limit {
            return;
        }
        let cell = Lot::cell(x as usize, y as usize);
        let raw = self.lot.water[cell];
        if raw == 0xff {
            return;
        }
        let zoom = self.camera.zoom.index();
        let rot_val = rotate_cardinal_mask(raw, self.camera.rotation) & 0x0f;
        let half_w = self
            .assets
            .floor(0, zoom)
            .map_or(self.camera.zoom.tile_width() / 2, |img| {
                img.width as i32 / 2
            });
        let Some(image) = self.assets.water_tile(rot_val, zoom) else {
            return;
        };
        let img_w = image.width;
        let img_h = image.height;
        // `0x4afaac`–`0x4afad6`: `y` shifts up by 4 at Near zoom and 1 at
        // Far/Medium zoom; `x` shifts left by 1 relative to normal floors.
        let y_adj = if self.camera.zoom == Zoom::Near { 4 } else { 1 };
        let at = [top_screen[0] - half_w - 1, top_screen[1] - y_adj];
        let max_h = self.canvas.height.min(self.clip_bottom.max(0) as usize);
        let (x0, x1, _) = clip_span(at[0], img_w, self.canvas.width);
        let (y0, y1, _) = clip_span(at[1], img_h, max_h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        // The light of the view tile's centre (0x4aef73..0x4aef90).
        let center = view_tile_centre([x, y], self.camera.rotation);
        let byte = self.lot.light_at(0, center, self.camera.rotation);
        let light = Light::from_byte(byte, self.lot.brightest());
        // `0x4c1f9d`–`0x4c1fb1`: ground depth + 0x50 (80 = `floor_base + 15`),
        // stepping row-by-row through `R[y - origin_y]` anchored at `at[1]`.
        let (floor_base, first_row) = self.depth.floor_base(view, height, 1, at[1]);
        let water_base = floor_base.saturating_add(15);
        self.commands.push(DrawCmd {
            y0,
            y1,
            kind: DrawCmdKind::WaterOverlay {
                sprite: SpriteRef::Water(rot_val, zoom),
                at,
                clip_bottom: self.clip_bottom,
                light,
                water_base,
                first_row,
            },
        });
    }

    /// Casts the floor shadow of tile (`x`, `y`) on `level`, whose view top
    /// corner is `view` at terrain height `height`: that of the first object on
    /// the tile that has one (see [`crate::shadows`]).
    ///
    /// Placement follows `0x4adac0` → `0x4b9613` → `0x4b97ea` and
    /// `0x4ae8cc`–`0x4ae9d3`: project the tile centre `[x * 16 + 8, y * 16 + 8]`
    /// at its rounded terrain altitude (`0x478dfe`), then subtract half the
    /// tile's width (`[esi + 0x5c]`) and height (`[esi + 0x64]`). Depth still
    /// anchors from the tile's top corner (`0x4c9e38`) and steps from the
    /// shadow's top row (`0x4ae93e`–`0x4ae9ab`).
    fn shadow(&mut self, level: i32, [x, y]: [i32; 2], view: [i32; 2], height: i32) {
        if !self.options.shadows {
            return;
        }
        let Some((code, strength)) =
            shadow_of_tile(self.world, self.assets, self.camera.rotation, level, [x, y])
        else {
            return;
        };
        let index = (level - 1) as usize;
        // The strength reads the tile's light (0x4b4499 at 0x4ae995): the
        // light 0x467482 gives the view tile's centre (0x434c98 at
        // 0x4ada8b, set at 0x4adaa9), which each split half's own light
        // hands back once drawn (0x4ade27, 0x4ae046, 0x4ae4d5).
        let center = view_tile_centre([x, y], self.camera.rotation);
        let byte = self.lot.light_at(index, center, self.camera.rotation);
        let strength = i32::from(strength) + 255
            - Light::drawn_byte(byte, self.lot.brightest()).unwrap_or(255) as i32;
        let zoom = self.camera.zoom.index();
        // The mask sits where the plain floor tile would, centred by the
        // tile's width rather than its own.
        let tile = self.assets.floor(0, zoom).map(|image| image.width);
        let Some(mask) = self.assets.shadow_mask(zoom, code) else {
            return;
        };
        let (mask_w, mask_h) = (mask.width, mask.height);
        let at = shadow_origin(self.camera, self.lot, [x, y], level, tile.unwrap_or(mask_w));
        let (x0, x1, _) = clip_span(at[0], mask_w, self.canvas.width);
        let (y0, y1, _) = clip_span(at[1], mask_h, self.canvas.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let (base_d, first_row) = self.depth.floor_base(view, height, level, at[1]);
        self.commands.push(DrawCmd {
            y0,
            y1,
            kind: DrawCmdKind::ShadowMask {
                zoom,
                code,
                at,
                strength,
                base_d,
                first_row,
            },
        });
    }

    /// Draws a grass tile in the original's four-pixel columns (see
    /// [`crate::grass`]), straight from the palette: no room's light falls
    /// on it (0x49da21).
    fn terrain(&mut self, tile: [i32; 2]) {
        let Some(grass) = self.grass else {
            return;
        };
        let view = self.camera.rotate_tile(tile);
        let Some((shades, colors)) = grass.tile(view) else {
            return;
        };
        let rotation = usize::from(self.camera.rotation & 3);
        let h = self.lot.heights[Lot::cell(tile[0] as usize, tile[1] as usize)];
        let heights: [u8; 4] = std::array::from_fn(|n| h[(n + 4 - rotation) & 3]);
        // The left corner, at height 0; columns start a row above it.
        let corner = self.camera.project([view[0], view[1] + 1], 1, 0);
        let zoom = self.camera.zoom.level();
        let width = 16 << zoom;
        // Skip a tile wholly off the canvas, even on the highest ground.
        let reach = width + (255 << (zoom + 1));
        let size = [self.canvas.width, self.canvas.height].map(|n| n as i32);
        if (0..2).any(|i| corner[i] < -reach || corner[i] > size[i].saturating_add(reach)) {
            return;
        }
        let left = corner[0] + GRASS_COLUMN;
        let bottom = corner[1] + GRASS_ROW;
        let canvas_w = i64::try_from(self.canvas.width).unwrap_or(i64::MAX);
        if i64::from(left) + i64::from(width) <= 0 || i64::from(left) >= canvas_w {
            return;
        }
        let shift = zoom + 1;
        let y_left = bottom.saturating_sub(i32::from(heights[0]) << shift);
        let y_top = bottom.saturating_sub((i32::from(heights[1]) + 2) << shift);
        let y_right = bottom.saturating_sub(i32::from(heights[2]) << shift);
        let y_bot = bottom.saturating_sub((i32::from(heights[3]) - 2) << shift);
        let min_y = y_left.min(y_top).min(y_right).min(y_bot).saturating_sub(8);
        let max_y = y_left
            .max(y_top)
            .max(y_right)
            .max(y_bot)
            .saturating_add(4 << shift)
            .saturating_add(8);
        let max_h = self.canvas.height.min(self.clip_bottom.max(0) as usize);
        let y0 = min_y.clamp(0, max_h as i32) as usize;
        let y1 = max_y.clamp(y0 as i32, max_h as i32) as usize;
        if y0 >= y1 {
            return;
        }
        if let Some(record) = &mut self.view
            && (min_y < 0 || max_y > max_h as i32)
        {
            // Grass stops at the viewport's bottom, or the canvas's.
            let clip_bottom = max_h as i32;
            grass::for_each_column(left, bottom, heights, shades, colors, zoom, |column| {
                record.note_grass_column(&column, clip_bottom);
            });
        }
        let depth = self.depth.grass(view, i32::from(heights[1]));
        let depth_clamped = crate::canvas::clamp_depth(depth);
        self.commands.push(DrawCmd {
            y0,
            y1,
            kind: DrawCmdKind::GrassTile {
                view,
                heights,
                shades,
                colors,
                left,
                bottom,
                zoom,
                depth,
                depth_clamped,
                clip_bottom: self.clip_bottom,
            },
        });
    }

    /// Whether view tile `[vx, vy]` is buildable for the Buy/Build Mode lot
    /// grid (`0x4c3c23`: lot tile inside `1..size - 1` with ground flag `0x20`
    /// clear in array `8`).
    fn tile_buildable(&self, [vx, vy]: [i32; 2]) -> bool {
        let [lx, ly] = self.camera.unrotate_tile([vx, vy]);
        let limit = self.lot.size as i32 - 1;
        if lx < 1 || lx >= limit || ly < 1 || ly >= limit {
            return false;
        }
        let Some(flags) = self.world.arrays.get(&8) else {
            return true;
        };
        let cell = Lot::cell(lx as usize, ly as usize);
        flags.data.get(cell).is_none_or(|&byte| (byte & 0x20) == 0)
    }

    /// Draws the Buy/Build Mode dotted black lot placement grid on an
    /// unfloored ground tile (`0x4c42f0`, `0x4c3ba4`, `0x4c37f2` / `0x4c391d`):
    /// bit 1 is the tile's top-left edge and bit 2 its top-right edge, stepped
    /// by 2 pixels on flat tiles and 4 pixels on sloped tiles (`0x4c3af9` /
    /// `0x4c3c72`).
    fn terrain_grid(&mut self, [x, y]: [i32; 2]) {
        let cell = Lot::cell(x as usize, y as usize);
        // Native `0x4c42f0` calls `0x4862ed` and skips tiles with a floor.
        if self.lot.levels[0].floors[cell] != 0 {
            return;
        }
        let view = self.camera.rotate_tile([x, y]);
        let mask = if self.tile_buildable(view) {
            3u8
        } else {
            let mut m = 0u8;
            if view[0] > 0 && self.tile_buildable([view[0] - 1, view[1]]) {
                m |= 1;
            }
            if view[1] > 0 && self.tile_buildable([view[0], view[1] - 1]) {
                m |= 2;
            }
            m
        };
        if mask == 0 {
            return;
        }
        let rotation = usize::from(self.camera.rotation & 3);
        let h = self.lot.heights[cell];
        let heights: [u8; 4] = std::array::from_fn(|n| h[(n + 4 - rotation) & 3]);
        let corner = self.camera.project([view[0], view[1] + 1], 1, 0);
        let zoom = self.camera.zoom.level();
        let half_w = 8i32 << zoom;
        let reach = (half_w * 2) + (255 << (zoom + 1));
        let size = [self.canvas.width, self.canvas.height].map(|n| n as i32);
        if (0..2).any(|i| corner[i] < -reach || corner[i] > size[i].saturating_add(reach)) {
            return;
        }
        let left = corner[0] + GRASS_COLUMN;
        let base_y = corner[1] + GRASS_ROW;
        let shift = zoom + 1;
        let y_left = base_y - (i32::from(heights[0]) << shift);
        let y_top = base_y - ((i32::from(heights[1]) + 2) << shift);
        let y_right = base_y - (i32::from(heights[2]) << shift);
        let flat = heights[0] == heights[1] && heights[0] == heights[2] && heights[0] == heights[3];
        let step = if flat { 2 } else { 4 };
        let max_h = self.canvas.height.min(self.clip_bottom.max(0) as usize);
        let fixed_safe = [y_left, y_top, y_right]
            .into_iter()
            .all(|v| (-32768..=32767).contains(&v));
        let (y0, y1) = if fixed_safe {
            let min_y = y_left.min(y_top).min(y_right).saturating_sub(2);
            let max_y = y_left.max(y_top).max(y_right).saturating_add(3);
            let y0 = min_y.clamp(0, max_h as i32) as usize;
            let y1 = max_y.clamp(y0 as i32, max_h as i32) as usize;
            (y0, y1)
        } else {
            (0, max_h)
        };
        if y0 >= y1 {
            return;
        }
        self.commands.push(DrawCmd {
            y0,
            y1,
            kind: DrawCmdKind::TerrainGrid {
                left,
                y_left,
                y_top,
                y_right,
                half_w,
                step,
                mask,
                clip_bottom: self.clip_bottom,
            },
        });
    }
}

/// Draws one grass tile (`0x49dacd`, `0x49da21`, `0x49d8fb`), clipping its
/// columns and blades vertically to `[0, clip_bottom)` (the active house
/// viewport bottom `word ptr [0x6f0c14]`).
#[cfg(test)]
pub(super) fn draw_grass_tile(
    lot: &Lot,
    grass: &Grass,
    depth_table: &Depth,
    camera: &Camera,
    [x, y]: [i32; 2],
    clip_bottom: i32,
    canvas: &mut Canvas,
) {
    let view = camera.rotate_tile([x, y]);
    let Some((shades, colors)) = grass.tile(view) else {
        return;
    };
    let rotation = usize::from(camera.rotation & 3);
    let h = lot.heights[Lot::cell(x as usize, y as usize)];
    let heights: [u8; 4] = std::array::from_fn(|n| h[(n + 4 - rotation) & 3]);
    let corner = camera.project([view[0], view[1] + 1], 1, 0);
    let zoom = camera.zoom.level();
    let width = 16 << zoom;
    let reach = width + (255 << (zoom + 1));
    let size = [canvas.width, canvas.height].map(|n| n as i32);
    if (0..2).any(|i| corner[i] < -reach || corner[i] > size[i].saturating_add(reach)) {
        return;
    }
    let depth = depth_table.grass(view, i32::from(heights[1]));
    let depth_clamped = crate::canvas::clamp_depth(depth);
    let left = corner[0] + GRASS_COLUMN;
    let canvas_w = i64::try_from(canvas.width).unwrap_or(i64::MAX);
    let palette = grass.packed_palette(view);
    let blade_info = grass.tile_blade_info(view, zoom);
    grass::for_each_column(
        left,
        corner[1] + GRASS_ROW,
        heights,
        shades,
        colors,
        zoom,
        |column| {
            if column.height <= 0 || i64::from(column.x) + 4 <= 0 || i64::from(column.x) >= canvas_w
            {
                return;
            }
            column.clipped(0, clip_bottom).for_each_row_packed_in_band(
                palette,
                i32::MIN,
                i32::MAX,
                |row, pixels| {
                    canvas.plot_grass_span(column.x, row, depth, depth_clamped, pixels);
                },
            );
            if let Some(info) = blade_info {
                let index = ((column.x - left) / 4) as usize;
                grass.for_each_blade_in_band(
                    info,
                    palette,
                    &column,
                    index,
                    clip_bottom,
                    i32::MIN,
                    i32::MAX,
                    |bx, top, bottom, color| {
                        canvas.plot_grass_blade(bx, top, bottom, depth, depth_clamped, color);
                    },
                );
            }
        },
    );
}

/// Rotates a 4-bit cardinal connectivity mask (`Arry 9` pool / `Arry 10` water)
/// right by `rotation & 3` bits while preserving the high nibble (`0x4614d6`,
/// rotation table `[0x6f4b70]` built at `0x53d310`–`0x53d39c`).
pub(super) fn rotate_cardinal_mask(mask: u8, rotation: u8) -> u8 {
    let rot = rotation & 3;
    if rot == 0 {
        return mask;
    }
    let lo = mask & 0x0f;
    let rotated = ((lo >> rot) | (lo << (4 - rot))) & 0x0f;
    (mask & 0xf0) | rotated
}

/// Computes the 4-bit view-rotated inner-corner coping mask for swimming pool
/// tile `[x, y]` (`0x461e39`–`0x461f75`, table `[0x6e52a0..0x6e52c8]`
/// initialized at `0x461d2f`–`0x461e38`): bits 0..3 select `SPR2 0x430..0x433`
/// (+ `zoom * 4`).
pub(super) fn pool_inner_corners(lot: &Lot, x: i32, y: i32, rotation: u8) -> u8 {
    struct CornerRule {
        self_req: u8,
        d1: [i32; 2],
        forbid1: u8,
        need1: u8,
        d2: [i32; 2],
        forbid2: u8,
        need2: u8,
        out_bit: u8,
    }
    const RULES: [CornerRule; 4] = [
        CornerRule {
            self_req: 0x03,
            d1: [-1, 0],
            forbid1: 0x01,
            need1: 0x08,
            d2: [0, -1],
            forbid2: 0x02,
            need2: 0x04,
            out_bit: 1,
        },
        CornerRule {
            self_req: 0x06,
            d1: [-1, 0],
            forbid1: 0x04,
            need1: 0x08,
            d2: [0, 1],
            forbid2: 0x02,
            need2: 0x01,
            out_bit: 2,
        },
        CornerRule {
            self_req: 0x09,
            d1: [0, -1],
            forbid1: 0x08,
            need1: 0x04,
            d2: [1, 0],
            forbid2: 0x01,
            need2: 0x02,
            out_bit: 8,
        },
        CornerRule {
            self_req: 0x0c,
            d1: [0, 1],
            forbid1: 0x08,
            need1: 0x01,
            d2: [1, 0],
            forbid2: 0x04,
            need2: 0x02,
            out_bit: 4,
        },
    ];
    if !lot.contains(x, y) {
        return 0;
    }
    let self_val = lot.pool[Lot::cell(x as usize, y as usize)];
    let mut bits = 0u8;
    for rule in &RULES {
        if (self_val & rule.self_req) != rule.self_req {
            continue;
        }
        let (x1, y1) = (x + rule.d1[0], y + rule.d1[1]);
        let (x2, y2) = (x + rule.d2[0], y + rule.d2[1]);
        if !lot.contains(x1, y1) || !lot.contains(x2, y2) {
            continue;
        }
        let v1 = lot.pool[Lot::cell(x1 as usize, y1 as usize)];
        if (v1 & rule.forbid1) != 0 || (v1 & rule.need1) == 0 {
            continue;
        }
        let v2 = lot.pool[Lot::cell(x2 as usize, y2 as usize)];
        if (v2 & rule.forbid2) != 0 || (v2 & rule.need2) == 0 {
            continue;
        }
        bits |= rule.out_bit;
    }
    rotate_cardinal_mask(bits, rotation)
}

/// Screen top-left of a tile's floor shadow mask (`0x4adac0` → `0x4b9613` →
/// `0x4b97ea`, `0x4ae8cc`–`0x4ae8e3`): project the tile centre at its rounded
/// terrain altitude (`0x478dfe`), then subtract half `tile_width` (matching
/// plain floor sprite alignment) and half the tile's screen height.
pub(super) fn shadow_origin(
    camera: &Camera,
    lot: &Lot,
    [x, y]: [i32; 2],
    level: i32,
    tile_width: usize,
) -> [i32; 2] {
    let center = [x * 16 + 8, y * 16 + 8];
    let altitude = lot.altitude_at(center);
    let steps = (altitude + 0.5).trunc().clamp(0.0, 255.0) as u8;
    let screen = project_fine_terrain(camera, lot, camera.rotate_fine(center), level, Some(steps));
    [
        screen[0] - tile_width as i32 / 2,
        screen[1] - camera.zoom.tile_height() / 2,
    ]
}

/// The wall style whose cut-down shape a cut window wall (style 22) and wall
/// caps take (`0x53ead5`, `0x53e652`).
pub(super) const PLAIN_STYLE: u16 = 1;

/// Walks an object-grid linked list head `next` and returns the shadow code
/// (turned by `rotation`) and strength of the first visible shadow caster.
pub(crate) fn shadow_of_chain(
    world: &World,
    assets: &mut Assets,
    rotation: u8,
    mut next: i16,
) -> Option<(u8, i16)> {
    // A chain longer than the lot's objects has looped.
    for _ in 0..world.objects.len() {
        let o = u16::try_from(next)
            .ok()
            .and_then(|id| world.objects.get(&id))?;
        let visible = o.data.get(HIDDEN).is_none_or(|&w| w == 0)
            && o.data.get(FLAGS).is_none_or(|&w| w & ZERO_EXTENT == 0);
        if visible
            && let Some(definition) = assets.definition_ref(o.guid)
            && !matches!(definition.kind, 2 | 9)
            && let Some(code) = definition.shadow
        {
            let facing = o.data.get(FACING).copied().unwrap_or(0) / 2;
            let code = shadows::rotate(code, facing.max(0) as u8);
            let code = shadows::rotate(code, rotation);
            return Some((code, definition.shadow_strength));
        }
        next = o.slots.first()?.object;
    }
    None
}

/// Floor sprite ID for a non-split tile storing `id` on `level` (`1` or `2`),
/// drawn at camera rotation `camera` when the lot's level-1 floor array was
/// saved at `stored` ([`Lot::floor_rotation`]).
///
/// Floor IDs `10` and `11` are the road's centre-line dashes, one running
/// along each horizontal axis. The original has no rotated floor sprites: on
/// each odd-parity camera turn (`abs(old - new) & 1 != 0`), `0x4a7dfe`
/// (`0x4a8042` to `0x4a80b1`) swaps `10` and `11` (`id ^ 1`) in place across
/// `0..lot.size` of level 1's floor array (`[lot + 0x24]`), leaving level 2
/// (`[lot + 0x28]`) and split-tile wall floors alone. Loading passes
/// `force_no_swap = 1` (`0x4a861f`), so saved arrays keep the orientation of
/// their saved `camera_direction` (`HOUS 0`).
pub(super) fn floor_for_rotation(id: u16, level: i32, camera: u8, stored: u8) -> u16 {
    if level == 1 && (camera ^ stored) & 1 != 0 && matches!(id, 10 | 11) {
        id ^ 1
    } else {
        id
    }
}

/// The point, in lot sixteenths, at the centre of tile `[x, y]` as the
/// view at `rotation` has it (0x434c98 builds `tile << 4 | 8` in the
/// view): (8, 8) sixteenths into the tile in the view, so 8 or 7 into it
/// in the lot (`lot::first_half_holds`).
fn view_tile_centre([x, y]: [i32; 2], rotation: u8) -> [i32; 2] {
    let [fx, fy] = match rotation & 3 {
        1 => [8, 7],
        2 => [7, 7],
        3 => [7, 8],
        _ => [8, 8],
    };
    [x * 16 + fx, y * 16 + fy]
}
