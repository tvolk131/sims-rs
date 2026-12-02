//! The water and pool digging preview: validating and drawing pool water,
//! coping and pond tiles.

use super::*;

// ============================================================================
// 2. Water & Pool Digging Preview
// ============================================================================

/// Water excavation tools (`Build.iff STR# 133`: Pool `$75`, Water/Pond `$15`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WaterTool {
    Pool,
    Pond,
}

impl WaterTool {
    /// Per-tile excavation cost from `Build.iff STR# 133`.
    pub const fn tile_cost(self) -> i32 {
        match self {
            Self::Pool => 75,
            Self::Pond => 15,
        }
    }
}

/// Dig vs Ctrl-drag remove/fill action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WaterAction {
    Dig,
    Remove,
}

/// Input specification for a Water or Swimming Pool drag preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaterOverlay {
    pub tool: WaterTool,
    pub action: WaterAction,
    pub start: [i32; 2],
    pub end: [i32; 2],
}

/// Per-tile validation result for a Water / Pool preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WaterTileStatus {
    Valid,
    InvalidSlope,
    OutOfBounds,
    BlockedByRoad,
    BlockedByWall,
    BlockedByFloor,
    BlockedByObject,
    BlockedByWater,
}

impl WaterTileStatus {
    pub const fn is_valid(self) -> bool {
        matches!(self, Self::Valid)
    }
}

/// Coping border side bits indicating which neighbor direction holds pool water.
pub const COPING_WEST: u8 = 1;
pub const COPING_NORTH: u8 = 2;
pub const COPING_EAST: u8 = 4;
pub const COPING_SOUTH: u8 = 8;
pub const COPING_CORNER: u8 = 0x10;

/// One interior tile of a Water or Pool drag preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaterPreviewTile {
    pub tile: [i32; 2],
    pub status: WaterTileStatus,
}

/// One exterior border/coping tile around a Swimming Pool preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopingTile {
    pub tile: [i32; 2],
    /// Bitmask of [`COPING_WEST`], [`COPING_NORTH`], [`COPING_EAST`],
    /// [`COPING_SOUTH`], and [`COPING_CORNER`].
    pub edge_mask: u8,
    pub status: WaterTileStatus,
}

/// Validated Water / Pool preview plan ready to composite over [`Canvas`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaterPreviewPlan {
    pub tool: WaterTool,
    pub action: WaterAction,
    /// Normalized `[min, max]` inclusive tile rectangle.
    pub rect: [[i32; 2]; 2],
    /// Flat terrain height at the anchor tile (used for pool flatness checks).
    pub target_height: u8,
    pub tiles: Vec<WaterPreviewTile>,
    pub coping_tiles: Vec<CopingTile>,
    pub valid: bool,
    pub cost: i32,
}

/// Validates a [`WaterOverlay`] against `lot` (and optional `world`), matching
/// `cPoolTool::Validate` (`0x48fa7b`) and `cWaterTool` (`0x497178`).
pub fn validate_water_overlay(
    lot: &Lot,
    world: Option<&World>,
    overlay: &WaterOverlay,
) -> WaterPreviewPlan {
    let size = lot.size as i32;
    let (x0, x1) = ordered_pair(overlay.start[0], overlay.end[0]);
    let (y0, y1) = ordered_pair(overlay.start[1], overlay.end[1]);
    let rect = [[x0, y0], [x1, y1]];
    let target_height = tile_reference_height(lot, [x0, y0]);

    let x0c = x0.clamp(-1, size);
    let x1c = x1.clamp(-1, size);
    let y0c = y0.clamp(-1, size);
    let y1c = y1.clamp(-1, size);

    let mut tiles = Vec::new();
    for x in x0c..=x1c {
        for y in y0c..=y1c {
            let status = validate_water_tile(
                lot,
                world,
                [x, y],
                overlay.tool,
                overlay.action,
                target_height,
                false,
            );
            tiles.push(WaterPreviewTile {
                tile: [x, y],
                status,
            });
        }
    }

    let rect_within_clamp = x0 == x0c && x1 == x1c && y0 == y0c && y1 == y1c;
    let mut coping_tiles = Vec::new();
    if overlay.tool == WaterTool::Pool && overlay.action == WaterAction::Dig && rect_within_clamp {
        for x in (x0c - 1)..=(x1c + 1) {
            for y in (y0c - 1)..=(y1c + 1) {
                if x >= x0c && x <= x1c && y >= y0c && y <= y1c {
                    continue;
                }
                let mut mask = 0u8;
                if x == x0c - 1 {
                    mask |= COPING_EAST;
                }
                if x == x1c + 1 {
                    mask |= COPING_WEST;
                }
                if y == y0c - 1 {
                    mask |= COPING_SOUTH;
                }
                if y == y1c + 1 {
                    mask |= COPING_NORTH;
                }
                if mask.count_ones() >= 2 {
                    mask |= COPING_CORNER;
                }
                // Visual coping border surrounds the excavation rectangle; native
                // `cPoolTool::Validate` (`0x48fa7b`) validates the excavation
                // rectangle itself, so outer-lot-edge coping (`0` or `size-1`)
                // renders cleanly without invalidating a pool starting at `x=1`.
                let status = if lot.contains(x, y) {
                    let (tx, ty) = (x as usize, y as usize);
                    let floor = lot.levels[0].floors[Lot::cell(tx, ty)];
                    if is_road_floor(floor) {
                        WaterTileStatus::BlockedByRoad
                    } else if world.is_some_and(|w| has_water_mask(w, WATER_ARRAY_ID, tx, ty)) {
                        WaterTileStatus::BlockedByWater
                    } else {
                        WaterTileStatus::Valid
                    }
                } else {
                    WaterTileStatus::OutOfBounds
                };
                coping_tiles.push(CopingTile {
                    tile: [x, y],
                    edge_mask: mask,
                    status,
                });
            }
        }
    }

    let interior_valid = !tiles.is_empty() && tiles.iter().all(|t| t.status.is_valid());
    let valid = rect_within_clamp && interior_valid;

    // `0x48fa06`..`0x48fa0c`: charge only for newly excavated tiles, not tiles
    // that already hold the same pool/water surface.
    let new_tiles = tiles
        .iter()
        .filter(|t| {
            t.status.is_valid()
                && lot.contains(t.tile[0], t.tile[1])
                && !world.is_some_and(|w| {
                    let arr_id = match overlay.tool {
                        WaterTool::Pool => POOL_ARRAY_ID,
                        WaterTool::Pond => WATER_ARRAY_ID,
                    };
                    has_water_mask(w, arr_id, t.tile[0] as usize, t.tile[1] as usize)
                })
        })
        .count() as i32;
    let cost = match overlay.action {
        WaterAction::Dig if valid => new_tiles * overlay.tool.tile_cost(),
        _ => 0,
    };

    WaterPreviewPlan {
        tool: overlay.tool,
        action: overlay.action,
        rect,
        target_height,
        tiles,
        coping_tiles,
        valid,
        cost,
    }
}

fn validate_water_tile(
    lot: &Lot,
    world: Option<&World>,
    tile: [i32; 2],
    tool: WaterTool,
    action: WaterAction,
    target_height: u8,
    is_coping: bool,
) -> WaterTileStatus {
    // cPoolTool::Validate (`0x48fa95`..`0x48faee`): pool tiles must sit inside
    // `1..size-1` so there is at least a 1-tile perimeter around the lot.
    if !is_inner_tile(lot, tile) {
        return WaterTileStatus::OutOfBounds;
    }
    let (tx, ty) = (tile[0] as usize, tile[1] as usize);
    let cell = Lot::cell(tx, ty);
    let floor = lot.levels[0].floors[cell];

    if action == WaterAction::Remove {
        return if is_road_floor(floor) {
            WaterTileStatus::BlockedByRoad
        } else {
            WaterTileStatus::Valid
        };
    }

    if is_road_floor(floor) {
        return WaterTileStatus::BlockedByRoad;
    }

    // Native flatness check for both Pool (`0x48faf9`..`0x48fb11`) and Water/Pond
    // (`0x49838e`..`0x4983a6`, `0x4984aa`..`0x4984cf`): all four corners of every
    // selected tile must match the anchor's flat elevation `target_height`.
    let h = lot.heights[cell];
    if h[0] != target_height
        || h[1] != target_height
        || h[2] != target_height
        || h[3] != target_height
    {
        return WaterTileStatus::InvalidSlope;
    }

    if tile_has_any_wall(lot, tile) {
        return WaterTileStatus::BlockedByWall;
    }

    if !is_coping {
        if floor != 0 {
            return WaterTileStatus::BlockedByFloor;
        }
        if world.is_some_and(|w| match tool {
            WaterTool::Pool => has_water_mask(w, WATER_ARRAY_ID, tx, ty),
            WaterTool::Pond => has_water_mask(w, POOL_ARRAY_ID, tx, ty),
        }) {
            return WaterTileStatus::BlockedByWater;
        }
        if world.is_some_and(|w| tile_has_blocking_object(w, tile)) {
            return WaterTileStatus::BlockedByObject;
        }
    } else if world.is_some_and(|w| has_water_mask(w, WATER_ARRAY_ID, tx, ty)) {
        return WaterTileStatus::BlockedByWater;
    }

    WaterTileStatus::Valid
}

/// Composites a validated [`WaterPreviewPlan`] depth-correctly over `canvas`.
pub fn draw_water_overlay(
    lot: &Lot,
    camera: &Camera,
    plan: &WaterPreviewPlan,
    canvas: &mut Canvas,
) -> OverlayStats {
    let depth = Depth::new(camera);
    let mut stats = OverlayStats::default();

    // 1. Draw pool-border coping tiles first so the inner water rim can frame
    //    cleanly against them.
    for coping in &plan.coping_tiles {
        if !lot.contains(coping.tile[0], coping.tile[1]) {
            continue;
        }
        let corners =
            sloped_tile_vertices(lot, camera, &depth, coping.tile, GROUND_OVERLAY_DEPTH_BIAS);
        let ok = coping.status.is_valid();
        let (fill, edge, alpha) = if ok {
            // Warm Complete Collection pool-deck limestone coping.
            ([218, 212, 198], [244, 240, 232], 172u8)
        } else {
            stats.blocked_tiles += 1;
            ([220, 56, 56], [255, 148, 148], 150u8)
        };
        // Draw the coping strip biased toward the side bordering the pool.
        let strip = coping_strip_quad(corners, coping.edge_mask);
        stats.pixels_written += raster_quad_blended(canvas, strip, fill, alpha, false);
        stats.pixels_written += draw_quad_outline(canvas, strip, edge, 210);
        stats.tiles_drawn += 1;
    }

    // 2. Draw interior pool or pond water tiles.
    for entry in &plan.tiles {
        if !lot.contains(entry.tile[0], entry.tile[1]) {
            continue;
        }
        let corners =
            sloped_tile_vertices(lot, camera, &depth, entry.tile, GROUND_OVERLAY_DEPTH_BIAS);
        let ok = entry.status.is_valid() && plan.valid;
        let (fill, edge, alpha) = match (plan.tool, plan.action, ok) {
            (_, WaterAction::Remove, true) => ([204, 176, 112], [248, 224, 160], 132u8),
            (WaterTool::Pool, WaterAction::Dig, true) => {
                // Bright Complete Collection swimming-pool turquoise.
                ([44, 176, 232], [144, 232, 255], 168u8)
            }
            (WaterTool::Pond, WaterAction::Dig, true) => {
                // Deeper natural pond teal-blue.
                ([36, 112, 152], [92, 168, 196], 168u8)
            }
            (_, _, false) => {
                stats.blocked_tiles += 1;
                if entry.status == WaterTileStatus::InvalidSlope {
                    // Distinct amber-red highlight for invalid-slope tiles.
                    ([232, 88, 40], [255, 180, 120], 160u8)
                } else {
                    ([224, 48, 48], [255, 136, 136], 160u8)
                }
            }
        };
        stats.pixels_written += raster_quad_blended(canvas, corners, fill, alpha, false);
        stats.pixels_written += draw_quad_outline(canvas, corners, edge, 196);
        stats.tiles_drawn += 1;
    }

    stats
}

/// Convenience helper that validates and draws a [`WaterOverlay`] in one call.
pub fn draw_water_preview(
    lot: &Lot,
    world: Option<&World>,
    camera: &Camera,
    overlay: &WaterOverlay,
    canvas: &mut Canvas,
) -> (WaterPreviewPlan, OverlayStats) {
    let plan = validate_water_overlay(lot, world, overlay);
    let stats = draw_water_overlay(lot, camera, &plan, canvas);
    (plan, stats)
}

/// Narrows a coping border tile quad toward the edge(s) touching the pool so
/// both straight coping edges and the four corner stones meet seamlessly around
/// the pool perimeter.
fn coping_strip_quad(corners: [ScreenVertex; 4], edge_mask: u8) -> [ScreenVertex; 4] {
    // corners order: [0]=(0,0), [1]=(1,0), [2]=(1,1), [3]=(0,1)
    let bilerp = |u: f32, v: f32| {
        let top_x = corners[0].x + (corners[1].x - corners[0].x) * u;
        let top_y = corners[0].y + (corners[1].y - corners[0].y) * u;
        let top_z = corners[0].z + (corners[1].z - corners[0].z) * u;
        let bot_x = corners[3].x + (corners[2].x - corners[3].x) * u;
        let bot_y = corners[3].y + (corners[2].y - corners[3].y) * u;
        let bot_z = corners[3].z + (corners[2].z - corners[3].z) * u;
        ScreenVertex {
            x: top_x + (bot_x - top_x) * v,
            y: top_y + (bot_y - top_y) * v,
            z: top_z + (bot_z - top_z) * v,
        }
    };
    const RIM: f32 = 0.45;
    let (u0, u1) = if edge_mask & COPING_WEST != 0 {
        (0.0, RIM)
    } else if edge_mask & COPING_EAST != 0 {
        (1.0 - RIM, 1.0)
    } else {
        (0.0, 1.0)
    };
    let (v0, v1) = if edge_mask & COPING_NORTH != 0 {
        (0.0, RIM)
    } else if edge_mask & COPING_SOUTH != 0 {
        (1.0 - RIM, 1.0)
    } else {
        (0.0, 1.0)
    };
    [
        bilerp(u0, v0),
        bilerp(u1, v0),
        bilerp(u1, v1),
        bilerp(u0, v1),
    ]
}
