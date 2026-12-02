//! The terrain tool overlay: validating and drawing raise, lower, level,
//! grass and soil previews, and the slope limit raising and lowering keep.

use super::*;

// ============================================================================
// 1. Terrain Tool Visual Overlay
// ============================================================================

/// Complete Collection terrain sculpting and landscaping tools
/// (`Build.iff STR# 128`: Raise, Lower, Level, Grass + Ctrl-Grass Soil).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TerrainTool {
    Raise,
    Lower,
    Level,
    Grass,
    Soil,
}

impl TerrainTool {
    /// Native per-action/per-tile cost from `Build.iff STR# 128` (`$1`).
    pub const fn unit_cost(self) -> i32 {
        1
    }
}

/// Target geometry for a [`TerrainOverlay`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TerrainTarget {
    /// Vertex corner `[vx, vy]` in `0..=lot.size` (used by `Raise` / `Lower`).
    Vertex([i32; 2]),
    /// Tile rectangle from `start` to `end` inclusive (used by `Level`).
    Rect { start: [i32; 2], end: [i32; 2] },
    /// Tile brush centered at `center` with Chebyshev `radius` (`0` = single
    /// tile; used by `Grass` / `Soil`).
    Brush { center: [i32; 2], radius: u8 },
}

/// Input specification for a Build Mode terrain preview overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerrainOverlay {
    pub tool: TerrainTool,
    pub target: TerrainTarget,
}

/// Per-tile validation result for a terrain preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TerrainTileStatus {
    Valid,
    OutOfBounds,
    BlockedByRoad,
    BlockedByWall,
    BlockedByFloor,
    BlockedByObject,
    BlockedByWater,
    HeightLimit,
    SlopeLimit,
}

impl TerrainTileStatus {
    pub const fn is_valid(self) -> bool {
        matches!(self, Self::Valid)
    }
}

/// One tile covered by a terrain tool preview and its validation state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerrainPreviewTile {
    pub tile: [i32; 2],
    pub status: TerrainTileStatus,
}

/// Validated terrain overlay ready to render onto a [`Canvas`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerrainPreviewPlan {
    pub tool: TerrainTool,
    pub target: TerrainTarget,
    /// Reference height in terrain steps (anchor height for `Level`, target
    /// vertex height for `Raise`/`Lower`, center tile height for `Grass`/`Soil`).
    pub anchor_height: u8,
    pub tiles: Vec<TerrainPreviewTile>,
    pub valid: bool,
    pub cost: i32,
}

/// Validates a [`TerrainOverlay`] against `lot` (and optional `world` for
/// objects and pool/water arrays `9`/`10`).
pub fn validate_terrain_overlay(
    lot: &Lot,
    world: Option<&World>,
    overlay: &TerrainOverlay,
) -> TerrainPreviewPlan {
    let size = lot.size as i32;
    let mut tiles = Vec::new();
    let anchor_height = match overlay.target {
        TerrainTarget::Vertex(v) => corner_height(lot, v),
        TerrainTarget::Rect { start, .. } => tile_reference_height(lot, start),
        TerrainTarget::Brush { center, .. } => tile_reference_height(lot, center),
    };

    let candidate_tiles: Vec<[i32; 2]> = match overlay.target {
        TerrainTarget::Vertex([vx, vy]) => {
            if vx < 0 || vy < 0 || vx > size || vy > size {
                vec![[vx, vy]]
            } else {
                vec![[vx - 1, vy - 1], [vx, vy - 1], [vx - 1, vy], [vx, vy]]
            }
        }
        TerrainTarget::Rect { start, end } => {
            let (x0, x1) = ordered_pair(start[0], end[0]);
            let (y0, y1) = ordered_pair(start[1], end[1]);
            // Cap preview grid to valid lot-sized spans so pathological input
            // coordinates cannot allocate gigabytes.
            let x0c = x0.clamp(-1, size);
            let x1c = x1.clamp(-1, size);
            let y0c = y0.clamp(-1, size);
            let y1c = y1.clamp(-1, size);
            let mut out = Vec::new();
            for x in x0c..=x1c {
                for y in y0c..=y1c {
                    out.push([x, y]);
                }
            }
            out
        }
        TerrainTarget::Brush { center, radius } => {
            let r = i32::from(radius.min(8));
            let mut out = Vec::new();
            for dx in -r..=r {
                for dy in -r..=r {
                    out.push([center[0].saturating_add(dx), center[1].saturating_add(dy)]);
                }
            }
            out
        }
    };

    let vertex_limit_status = match (overlay.tool, overlay.target) {
        (TerrainTool::Raise, TerrainTarget::Vertex(v)) => {
            let h = corner_height(lot, v);
            let candidate = h.saturating_add(1).min(MAX_TERRAIN_HEIGHT);
            if candidate == h {
                Some(TerrainTileStatus::HeightLimit)
            } else if vertex_exceeds_slope(lot, v, i32::from(candidate)) {
                Some(TerrainTileStatus::SlopeLimit)
            } else {
                None
            }
        }
        (TerrainTool::Lower, TerrainTarget::Vertex(v)) => {
            let h = corner_height(lot, v);
            if h == 0 {
                Some(TerrainTileStatus::HeightLimit)
            } else if vertex_exceeds_slope(lot, v, i32::from(h) - 1) {
                Some(TerrainTileStatus::SlopeLimit)
            } else {
                None
            }
        }
        _ => None,
    };

    let is_sculpt = matches!(
        overlay.tool,
        TerrainTool::Raise | TerrainTool::Lower | TerrainTool::Level
    );

    for tile in candidate_tiles {
        let status = if let Some(limit) = vertex_limit_status {
            if !is_inner_tile(lot, tile) {
                TerrainTileStatus::OutOfBounds
            } else {
                limit
            }
        } else {
            validate_terrain_tile(lot, world, tile, is_sculpt)
        };
        tiles.push(TerrainPreviewTile { tile, status });
    }

    let valid = match overlay.tool {
        TerrainTool::Raise | TerrainTool::Lower => {
            // Vertex must sit strictly inside editable lot corners (`1..size-1`
            // interior tiles -> vertices `2..=size-2`, or any vertex touching at
            // least one valid tile with no blocked touching tiles).
            let vertex_in_bounds = match overlay.target {
                TerrainTarget::Vertex([vx, vy]) => vx >= 1 && vy >= 1 && vx < size && vy < size,
                _ => true,
            };
            vertex_in_bounds && !tiles.is_empty() && tiles.iter().all(|t| t.status.is_valid())
        }
        TerrainTool::Level => !tiles.is_empty() && tiles.iter().all(|t| t.status.is_valid()),
        TerrainTool::Grass | TerrainTool::Soil => tiles.iter().any(|t| t.status.is_valid()),
    };

    let valid_count = tiles.iter().filter(|t| t.status.is_valid()).count() as i32;
    let cost = match overlay.tool {
        TerrainTool::Raise | TerrainTool::Lower => {
            if valid {
                overlay.tool.unit_cost()
            } else {
                0
            }
        }
        TerrainTool::Level | TerrainTool::Grass | TerrainTool::Soil => {
            valid_count * overlay.tool.unit_cost()
        }
    };

    TerrainPreviewPlan {
        tool: overlay.tool,
        target: overlay.target,
        anchor_height,
        tiles,
        valid,
        cost,
    }
}

fn validate_terrain_tile(
    lot: &Lot,
    world: Option<&World>,
    tile: [i32; 2],
    is_sculpt: bool,
) -> TerrainTileStatus {
    if !is_inner_tile(lot, tile) {
        return TerrainTileStatus::OutOfBounds;
    }
    let (tx, ty) = (tile[0] as usize, tile[1] as usize);
    let cell = Lot::cell(tx, ty);
    let floor = lot.levels[0].floors[cell];
    if is_road_floor(floor) {
        return TerrainTileStatus::BlockedByRoad;
    }
    if world.is_some_and(|w| is_pool_or_water_tile(w, tx, ty)) {
        return TerrainTileStatus::BlockedByWater;
    }
    if floor != 0 {
        return TerrainTileStatus::BlockedByFloor;
    }
    if is_sculpt {
        if tile_has_any_wall(lot, tile) {
            return TerrainTileStatus::BlockedByWall;
        }
        if world.is_some_and(|w| tile_has_blocking_object(w, tile)) {
            return TerrainTileStatus::BlockedByObject;
        }
    }
    TerrainTileStatus::Valid
}

/// Draws a validated [`TerrainPreviewPlan`] over `canvas`, projected onto
/// `lot.heights` and depth-tested against `canvas.depth`.
pub fn draw_terrain_overlay(
    lot: &Lot,
    camera: &Camera,
    plan: &TerrainPreviewPlan,
    canvas: &mut Canvas,
) -> OverlayStats {
    let depth = Depth::new(camera);
    let mut stats = OverlayStats::default();

    let (valid_fill, valid_edge, fill_alpha) = match plan.tool {
        TerrainTool::Raise => ([72, 224, 128], [180, 255, 200], 96u8),
        TerrainTool::Lower => ([72, 184, 232], [180, 236, 255], 96u8),
        TerrainTool::Level => ([240, 212, 84], [255, 242, 168], 96u8),
        TerrainTool::Grass => ([56, 196, 68], [164, 248, 148], 108u8),
        TerrainTool::Soil => ([168, 116, 64], [224, 176, 120], 108u8),
    };
    let blocked_fill = [224, 52, 52];
    let blocked_edge = [255, 136, 136];

    for entry in &plan.tiles {
        let tile = entry.tile;
        if !lot.contains(tile[0], tile[1]) {
            continue;
        }
        let tile_ok = entry.status.is_valid()
            && (plan.valid || matches!(plan.tool, TerrainTool::Grass | TerrainTool::Soil));
        let (fill, edge) = if tile_ok {
            (valid_fill, valid_edge)
        } else {
            stats.blocked_tiles += 1;
            (blocked_fill, blocked_edge)
        };
        let corners = sloped_tile_vertices(lot, camera, &depth, tile, GROUND_OVERLAY_DEPTH_BIAS);
        stats.pixels_written += raster_quad_blended(canvas, corners, fill, fill_alpha, false);
        stats.pixels_written += draw_quad_outline(canvas, corners, edge, 210);
        stats.tiles_drawn += 1;
    }

    // For Raise / Lower, draw the vertex-brush crosshair + elevation arrow at
    // the projected terrain vertex.
    if let TerrainTarget::Vertex(vertex) = plan.target
        && vertex[0] >= 0
        && vertex[1] >= 0
        && vertex[0] <= lot.size as i32
        && vertex[1] <= lot.size as i32
    {
        let h = corner_height(lot, vertex);
        let p = project_corner_vertex(camera, &depth, vertex, f32::from(h) * 16.0, 1, 0);
        let color = if plan.valid { valid_edge } else { blocked_edge };
        let up = matches!(plan.tool, TerrainTool::Raise);
        stats.pixels_written += draw_vertex_brush_marker(canvas, p, up, camera.zoom.level(), color);
    }

    // For Level, draw the target flat-plane reference border at anchor_height.
    if plan.tool == TerrainTool::Level
        && let TerrainTarget::Rect { start, end } = plan.target
    {
        let (x0, x1) = ordered_pair(start[0], end[0]);
        let (y0, y1) = ordered_pair(start[1], end[1]);
        let size = lot.size as i32;
        if x0 >= 0 && y0 >= 0 && x1 < size && y1 < size {
            let elev = f32::from(plan.anchor_height) * 16.0;
            let outline_color = if plan.valid {
                [255, 255, 196]
            } else {
                blocked_edge
            };
            let rect_corners = [
                project_corner_vertex(camera, &depth, [x0, y0], elev, 1, 8),
                project_corner_vertex(camera, &depth, [x1 + 1, y0], elev, 1, 8),
                project_corner_vertex(camera, &depth, [x1 + 1, y1 + 1], elev, 1, 8),
                project_corner_vertex(camera, &depth, [x0, y1 + 1], elev, 1, 8),
            ];
            stats.pixels_written += draw_quad_outline(canvas, rect_corners, outline_color, 235);
        }
    }

    stats
}

/// Convenience helper that validates and draws a [`TerrainOverlay`] in one call.
pub fn draw_terrain_preview(
    lot: &Lot,
    world: Option<&World>,
    camera: &Camera,
    overlay: &TerrainOverlay,
    canvas: &mut Canvas,
) -> (TerrainPreviewPlan, OverlayStats) {
    let plan = validate_terrain_overlay(lot, world, overlay);
    let stats = draw_terrain_overlay(lot, camera, &plan, canvas);
    (plan, stats)
}

fn vertex_exceeds_slope(lot: &Lot, [vx, vy]: [i32; 2], candidate_h: i32) -> bool {
    let size = lot.size as i32;
    if vx < 0 || vy < 0 || vx > size || vy > size {
        return false;
    }
    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        let nx = vx + dx;
        let ny = vy + dy;
        if nx >= 0 && ny >= 0 && nx <= size && ny <= size {
            let nh = i32::from(corner_height(lot, [nx, ny]));
            if (candidate_h - nh).abs() > MAX_TERRAIN_SLOPE_DELTA {
                return true;
            }
        }
    }
    false
}
