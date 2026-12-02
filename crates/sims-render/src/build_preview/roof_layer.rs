//! Rasterizing a roof layer, and its sun shading.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_roof_layer(
    lot: &Lot,
    camera: &Camera,
    depth: &Depth,
    pattern: &RoofPattern,
    style: RoofStyle,
    slope: f32,
    base_level: i32,
    tile_set: &BTreeSet<[i32; 2]>,
    sun: [f32; 3],
    // The daylight cap when lit ([`RoofPreviewConfig::lit`]); None draws
    // every triangle at shade 1.
    brightest: Option<f32>,
    canvas: &mut Canvas,
    stats: &mut RoofStats,
) {
    // Build a half-tile (2x resolution) grid matching `cRoofMeshFactory`
    // (`0.5` tile steps at `0x56f7fa`), so even 1-tile wide rooms have a crisp
    // center ridge vertex.
    let mut min_tx = i32::MAX;
    let mut min_ty = i32::MAX;
    let mut max_tx = i32::MIN;
    let mut max_ty = i32::MIN;
    for &[tx, ty] in tile_set {
        min_tx = min_tx.min(tx);
        min_ty = min_ty.min(ty);
        max_tx = max_tx.max(tx);
        max_ty = max_ty.max(ty);
    }

    // Half-tile cell coordinates span `[0..w_sub] x [0..h_sub]` where each lot
    // tile `(tx, ty)` covers `2 x 2` half-cells.
    let w_sub = ((max_tx - min_tx + 1) * 2) as usize;
    let h_sub = ((max_ty - min_ty + 1) * 2) as usize;
    let vw = w_sub + 1;
    let vh = h_sub + 1;

    // Determine exact triangle coverage for each half-tile sub-cell.
    // Non-split tiles cover both triangles (`0b11`) with automatic ridge split.
    // Split-diagonal tiles (`NO_ROOM` + `Lot::halves`) force the sub-cell split
    // along the tile's diagonal wall (`ASCENDING` `(0,0)-(1,1)` or `DESCENDING`
    // `(1,0)-(0,1)`) and test each triangle's exact centroid against
    // `Lot::room_at`, giving exact diagonal triangle clipping with zero
    // stair-stepping along 45° walls.
    #[derive(Clone, Copy)]
    enum SubCell {
        Empty,
        Full,
        /// Forced `(0,0)-(1,1)` split: bit 0 = `(v00,v10,v11)`, bit 1 = `(v00,v11,v01)`.
        Split0011(u8),
        /// Forced `(1,0)-(0,1)` split: bit 0 = `(v00,v10,v01)`, bit 1 = `(v10,v11,v01)`.
        Split1001(u8),
    }
    impl SubCell {
        fn is_full(self) -> bool {
            matches!(self, Self::Full) || matches!(self, Self::Split0011(3) | Self::Split1001(3))
        }
        fn is_empty(self) -> bool {
            matches!(self, Self::Empty) || matches!(self, Self::Split0011(0) | Self::Split1001(0))
        }
        /// Whether any retained triangle in this half-tile sub-cell owns the
        /// cardinal boundary edge facing `(dx, dy)` (`(-1,0)`, `(1,0)`,
        /// `(0,-1)`, or `(0,1)`).
        fn owns_edge(self, dx: isize, dy: isize) -> bool {
            match self {
                Self::Empty => false,
                Self::Full => true,
                // bit 0 = (v00,v10,v11) owns -y (0,-1) and +x (1,0);
                // bit 1 = (v00,v11,v01) owns -x (-1,0) and +y (0,1).
                Self::Split0011(mask) => match (dx, dy) {
                    (0, -1) | (1, 0) => (mask & 1) != 0,
                    (-1, 0) | (0, 1) => (mask & 2) != 0,
                    _ => false,
                },
                // bit 0 = (v00,v10,v01) owns -y (0,-1) and -x (-1,0);
                // bit 1 = (v10,v11,v01) owns +x (1,0) and +y (0,1).
                Self::Split1001(mask) => match (dx, dy) {
                    (0, -1) | (-1, 0) => (mask & 1) != 0,
                    (1, 0) | (0, 1) => (mask & 2) != 0,
                    _ => false,
                },
            }
        }
    }
    let level_idx = (base_level - 1).clamp(0, 1) as usize;
    let mut sub_cells = vec![SubCell::Empty; w_sub * h_sub];
    for &[tx, ty] in tile_set {
        let sx0 = ((tx - min_tx) * 2) as usize;
        let sy0 = ((ty - min_ty) * 2) as usize;
        let cell = Lot::cell(tx as usize, ty as usize);
        let split_halves = lot.levels[level_idx]
            .rooms
            .as_ref()
            .is_some_and(|r| r[cell] == sims_sim::rooms::NO_ROOM)
            .then(|| lot.halves.get(&[base_level as u8, tx as u8, ty as u8]))
            .flatten();
        let is_indoor_fine = |fx: i32, fy: i32| {
            lot.room_at(level_idx, [tx * 16 + fx, ty * 16 + fy], 0)
                .is_some_and(|r| !lot.outdoor_rooms.contains(&r))
        };
        for dx in 0..2 {
            for dy in 0..2 {
                let sub = if let Some(halves) = split_halves {
                    // Triangles 3 (`fx > fy`) and 1 (the rest, the diagonal
                    // too) split along ascending `(0,0)-(1,1)`; triangles 2
                    // (`fx + fy > 16`) and 4 (the rest) along descending
                    // `(1,0)-(0,1)` (0x4675f1, 0x46762c; rotation 0).
                    let ascending = halves.iter().any(|&(t, _)| t == 1 || t == 3);
                    let ox = dx as i32 * 8;
                    let oy = dy as i32 * 8;
                    if ascending {
                        // Tri 0: (0,0)-(8,0)-(8,8), centroid ≈ (5, 3) -> fx > fy
                        // Tri 1: (0,0)-(8,8)-(0,8), centroid ≈ (3, 5) -> fy > fx
                        let mut mask = 0u8;
                        if is_indoor_fine(ox + 5, oy + 3) {
                            mask |= 1;
                        }
                        if is_indoor_fine(ox + 3, oy + 5) {
                            mask |= 2;
                        }
                        if mask == 0 {
                            SubCell::Empty
                        } else if mask == 3 {
                            SubCell::Full
                        } else {
                            SubCell::Split0011(mask)
                        }
                    } else {
                        // Tri 0: (0,0)-(8,0)-(0,8), centroid ≈ (3, 3) -> fx + fy < 8
                        // Tri 1: (8,0)-(8,8)-(0,8), centroid ≈ (5, 5) -> fx + fy > 8
                        let mut mask = 0u8;
                        if is_indoor_fine(ox + 3, oy + 3) {
                            mask |= 1;
                        }
                        if is_indoor_fine(ox + 5, oy + 5) {
                            mask |= 2;
                        }
                        if mask == 0 {
                            SubCell::Empty
                        } else if mask == 3 {
                            SubCell::Full
                        } else {
                            SubCell::Split1001(mask)
                        }
                    }
                } else {
                    SubCell::Full
                };
                sub_cells[(sx0 + dx) * h_sub + (sy0 + dy)] = sub;
            }
        }
    }

    // Roof rests on top of `base_level`'s walls (`roof_level = base_level + 1`).
    let roof_level = base_level + 1;

    // Compute per-vertex roof height in world units above the eaves.
    let gable_along_x = (max_tx - min_tx) >= (max_ty - min_ty);
    let mut vertex_world_h = vec![0.0f32; vw * vh];
    let v_idx = |vx: usize, vy: usize| vx * vh + vy;

    // Compute Chebyshev distance (in half-tile steps) from the boundary of the
    // roofed region for every vertex. A vertex touching any non-full (empty or
    // diagonally clipped) sub-cell sits on an eave (`dist = 0`).
    let mut dist = vec![0i32; vw * vh];
    let cell_full = |cx: isize, cy: isize| -> bool {
        cx >= 0
            && cy >= 0
            && (cx as usize) < w_sub
            && (cy as usize) < h_sub
            && sub_cells[cx as usize * h_sub + cy as usize].is_full()
    };
    let cell_owns_edge = |cx: isize, cy: isize, dx: isize, dy: isize| -> bool {
        cx >= 0
            && cy >= 0
            && (cx as usize) < w_sub
            && (cy as usize) < h_sub
            && sub_cells[cx as usize * h_sub + cy as usize].owns_edge(dx, dy)
    };
    let mut queue = std::collections::VecDeque::new();
    for vx in 0..vw {
        for vy in 0..vh {
            let ix = vx as isize;
            let iy = vy as isize;
            let all_four = cell_full(ix - 1, iy - 1)
                && cell_full(ix, iy - 1)
                && cell_full(ix - 1, iy)
                && cell_full(ix, iy);
            if !all_four {
                dist[v_idx(vx, vy)] = 0;
                queue.push_back((vx, vy));
            } else {
                dist[v_idx(vx, vy)] = i32::MAX;
            }
        }
    }
    while let Some((vx, vy)) = queue.pop_front() {
        let d0 = dist[v_idx(vx, vy)];
        for dx in -1isize..=1 {
            for dy in -1isize..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let nx = vx as isize + dx;
                let ny = vy as isize + dy;
                if nx >= 0 && ny >= 0 && (nx as usize) < vw && (ny as usize) < vh {
                    let ni = v_idx(nx as usize, ny as usize);
                    if dist[ni] > d0 + 1 {
                        dist[ni] = d0 + 1;
                        queue.push_back((nx as usize, ny as usize));
                    }
                }
            }
        }
    }

    // For gable roofs, compute distance strictly perpendicular to the ridge axis.
    let mut gable_dist = vec![0i32; vw * vh];
    if style == RoofStyle::Gable {
        let mut gq = std::collections::VecDeque::new();
        for vx in 0..vw {
            for vy in 0..vh {
                let ix = vx as isize;
                let iy = vy as isize;
                let on_eave = if gable_along_x {
                    // Ridge runs along X -> eaves are along Y boundaries.
                    // A vertex is off the eave only when at least one side along X
                    // has both Y-adjacent sub-cells meeting cleanly across the Y edge.
                    let left_closed =
                        cell_owns_edge(ix - 1, iy - 1, 0, 1) && cell_owns_edge(ix - 1, iy, 0, -1);
                    let right_closed =
                        cell_owns_edge(ix, iy - 1, 0, 1) && cell_owns_edge(ix, iy, 0, -1);
                    !(left_closed || right_closed)
                } else {
                    // Ridge runs along Y -> eaves are along X boundaries.
                    let top_closed =
                        cell_owns_edge(ix - 1, iy - 1, 1, 0) && cell_owns_edge(ix, iy - 1, -1, 0);
                    let bot_closed =
                        cell_owns_edge(ix - 1, iy, 1, 0) && cell_owns_edge(ix, iy, -1, 0);
                    !(top_closed || bot_closed)
                };
                if on_eave {
                    gable_dist[v_idx(vx, vy)] = 0;
                    gq.push_back((vx, vy));
                } else {
                    gable_dist[v_idx(vx, vy)] = i32::MAX;
                }
            }
        }
        let dirs: [(isize, isize); 2] = if gable_along_x {
            [(0, -1), (0, 1)]
        } else {
            [(-1, 0), (1, 0)]
        };
        while let Some((vx, vy)) = gq.pop_front() {
            let d0 = gable_dist[v_idx(vx, vy)];
            for (dx, dy) in dirs {
                let nx = vx as isize + dx;
                let ny = vy as isize + dy;
                if nx >= 0 && ny >= 0 && (nx as usize) < vw && (ny as usize) < vh {
                    let ni = v_idx(nx as usize, ny as usize);
                    if gable_dist[ni] > d0 + 1 {
                        gable_dist[ni] = d0 + 1;
                        gq.push_back((nx as usize, ny as usize));
                    }
                }
            }
        }
    }

    for vx in 0..vw {
        for vy in 0..vh {
            let i = v_idx(vx, vy);
            let d = dist[i].max(0) as f32;
            vertex_world_h[i] = match style {
                RoofStyle::Hip => d * HALF_TILE_WORLD_UNITS * slope,
                RoofStyle::Gable => {
                    let gd = gable_dist[i].clamp(0, 64) as f32;
                    gd * HALF_TILE_WORLD_UNITS * slope
                }
                RoofStyle::Mansard => {
                    // Steep outer skirt for the first full tile (2 half-steps),
                    // then a shallow upper crown.
                    let skirt =
                        d.min(2.0) * HALF_TILE_WORLD_UNITS * (slope * 1.4).min(MAX_ROOF_SLOPE);
                    let crown = (d - 2.0).max(0.0) * HALF_TILE_WORLD_UNITS * (slope * 0.15);
                    skirt + crown
                }
                RoofStyle::Flat => {
                    // Slight raised parapet rim around perimeter vertices.
                    if d == 0.0 { 0.25 } else { 0.0 }
                }
            };
        }
    }

    // Project a half-tile vertex `(vx, vy)` anchored to its supporting terrain
    // height (`0x56ed12`–`0x56ed41`), then add the pitch increment
    // (`0x56ee4b`–`0x56ee73`), so rooms on separate terraces get accurate eaves.
    let make_vertex = |vx: usize, vy: usize, world_h: f32| -> RoofVertex {
        let fine_ix = min_tx * 16 + vx as i32 * 8;
        let fine_iy = min_ty * 16 + vy as i32 * 8;
        let max_fine = (lot.size as i32 * 16).saturating_sub(1).max(0);
        let terrain_steps =
            lot.altitude_at([fine_ix.clamp(0, max_fine), fine_iy.clamp(0, max_fine)]);
        let view = rotate_fine_f32(camera.rotation, [fine_ix as f32, fine_iy as f32]);
        let elev_near = terrain_steps * 16.0 + world_h * NEAR_PX_PER_WORLD_UNIT;
        let [sx, sy] = camera.project_fine_f32(view, roof_level, elev_near);
        let z = depth.point(view, elev_near, roof_level);
        RoofVertex {
            sx,
            sy,
            z,
            // World position in view space for directional sun lighting.
            wx: view[0] * (TILE_WORLD_UNITS / 16.0),
            wy: view[1] * (TILE_WORLD_UNITS / 16.0),
            wz: terrain_steps * (16.0 / NEAR_PX_PER_WORLD_UNIT) + world_h,
            u: (vx as f32) * 0.5,
            v: (vy as f32) * 0.5,
        }
    };

    // Emit and rasterize up to 2 triangles per covered half-tile cell.
    for sx in 0..w_sub {
        for sy in 0..h_sub {
            let cell_kind = sub_cells[sx * h_sub + sy];
            if cell_kind.is_empty() {
                continue;
            }
            let h00 = vertex_world_h[v_idx(sx, sy)];
            let h10 = vertex_world_h[v_idx(sx + 1, sy)];
            let h11 = vertex_world_h[v_idx(sx + 1, sy + 1)];
            let h01 = vertex_world_h[v_idx(sx, sy + 1)];

            let v00 = make_vertex(sx, sy, h00);
            let v10 = make_vertex(sx + 1, sy, h10);
            let v11 = make_vertex(sx + 1, sy + 1, h11);
            let v01 = make_vertex(sx, sy + 1, h01);

            let (tris, tri_mask) = match cell_kind {
                SubCell::Split0011(mask) => ([[v00, v10, v11], [v00, v11, v01]], mask),
                SubCell::Split1001(mask) => ([[v00, v10, v01], [v10, v11, v01]], mask),
                SubCell::Full => {
                    // Split along the diagonal that preserves crisp hip ridges.
                    let split_00_11 = (h00 - h11).abs() <= (h10 - h01).abs();
                    if split_00_11 {
                        ([[v00, v10, v11], [v00, v11, v01]], 0b11)
                    } else {
                        ([[v00, v10, v01], [v10, v11, v01]], 0b11)
                    }
                }
                SubCell::Empty => continue,
            };

            for (ti, tri) in tris.into_iter().enumerate() {
                if (tri_mask & (1 << ti)) == 0 {
                    continue;
                }
                let shade = brightest.map_or(1.0, |b| triangle_roof_shade(tri, sun, b));
                stats.pixels_written += raster_roof_triangle(canvas, tri, pattern, shade);
                stats.triangles_drawn += 1;
            }

            // Close vertical gable-end walls where a Gable roof terminates
            // above the eaves at an exterior boundary.
            if style == RoofStyle::Gable {
                let neighbors = [
                    ((-1isize, 0isize), (sx, sy, h00), (sx, sy + 1, h01)),
                    ((1, 0), (sx + 1, sy, h10), (sx + 1, sy + 1, h11)),
                    ((0, -1), (sx, sy, h00), (sx + 1, sy, h10)),
                    ((0, 1), (sx, sy + 1, h01), (sx + 1, sy + 1, h11)),
                ];
                for ((dx, dy), (ax, ay, ha), (bx, by, hb)) in neighbors {
                    if cell_kind.owns_edge(dx, dy)
                        && !cell_owns_edge(sx as isize + dx, sy as isize + dy, -dx, -dy)
                        && (ha > 0.01 || hb > 0.01)
                    {
                        let top_a = make_vertex(ax, ay, ha);
                        let top_b = make_vertex(bx, by, hb);
                        let bot_a = make_vertex(ax, ay, 0.0);
                        let bot_b = make_vertex(bx, by, 0.0);
                        let gable_shade = brightest.map_or(1.0, |b| (0.72 * b).clamp(0.25, 1.0));
                        if ha > 0.01 {
                            stats.pixels_written += raster_roof_triangle(
                                canvas,
                                [bot_a, top_a, top_b],
                                pattern,
                                gable_shade,
                            );
                            stats.triangles_drawn += 1;
                        }
                        if hb > 0.01 {
                            stats.pixels_written += raster_roof_triangle(
                                canvas,
                                [bot_a, top_b, bot_b],
                                pattern,
                                gable_shade,
                            );
                            stats.triangles_drawn += 1;
                        }
                    }
                }
            }
        }
    }
}

/// Sun direction in view space matching `grass::light_table_at` (`+x` azimuth,
/// time-of-day zenith `0.1π / 0.2π / 0.3π`).
pub(super) fn roof_sun_direction(time_of_day: i16) -> [f32; 3] {
    let tenths = match time_of_day {
        0 => 0.1,
        1 | 3 => 0.2,
        2 => 0.3,
        _ => 0.1,
    };
    let lat = f64::from(std::f32::consts::PI) * tenths;
    let s = libm::sin(lat) as f32;
    let c = libm::cos(lat) as f32;
    [s, 0.0, c]
}

fn triangle_roof_shade(tri: [RoofVertex; 3], sun: [f32; 3], brightest: f32) -> f32 {
    let ax = tri[1].wx - tri[0].wx;
    let ay = tri[1].wy - tri[0].wy;
    let az = tri[1].wz - tri[0].wz;
    let bx = tri[2].wx - tri[0].wx;
    let by = tri[2].wy - tri[0].wy;
    let bz = tri[2].wz - tri[0].wz;
    let mut nx = ay * bz - az * by;
    let mut ny = az * bx - ax * bz;
    let mut nz = ax * by - ay * bx;
    // Keep roof normals pointing skyward (`+z`).
    if nz < 0.0 {
        nx = -nx;
        ny = -ny;
        nz = -nz;
    }
    let len = (nx * nx + ny * ny + nz * nz).sqrt();
    if len <= 1e-6 {
        return (0.85 * brightest).clamp(0.2, 1.0);
    }
    let dot = (nx * sun[0] + ny * sun[1] + nz * sun[2]) / len;
    // Ambient floor + directional sun term matching Sims 1 daylight contrast.
    let diffuse = 0.42 + 0.58 * dot.clamp(0.0, 1.0);
    (diffuse * brightest).clamp(0.2, 1.0)
}
