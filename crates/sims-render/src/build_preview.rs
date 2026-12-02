//! Build Mode Part 2 visual rendering primitives:
//!
//! 1. **Terrain tool overlay** (`Raise`, `Lower`, `Level`, `Grass`, `Soil` —
//!    `Build.iff STR# 128`, `cSimpleAltTool`, `cLevelDirtTool`, `cGrassTool`):
//!    projects sloped tile highlights, vertex-brush elevation markers, and
//!    valid/blocked tinting onto the lot's heightfield (`Lot::heights`).
//! 2. **Water & Pool digging preview** (`cPoolTool` `0x48e94c`–`0x48fe8b`,
//!    `cWaterTool` `0x497178`–`0x497e48`, `Build.iff STR# 133`): validates
//!    bounds, flatness, and obstructions, then composites translucent pool
//!    water, pool-border coping/edge tiles, natural pond water, and red
//!    blocked/invalid-slope indicators depth-correctly over [`Canvas`].
//! 3. **Roof style & pitch catalog + isometric preview renderer**
//!    (`0x4153c4` `GameData/Roofs/`, `cWinRoofPanel` `0x529d31`–`0x52a1f2`,
//!    `cRoofLayer` `0x56ea40`–`0x56f2a0`, `cRoofMeshFactory`
//!    `0x56f567`–`0x56f8a0`): loads Complete Collection's `32×32` BMP roof
//!    pattern catalog and rasterizes textured, sun-shaded, depth-buffered
//!    isometric roof previews matching `Sims.exe`'s pitch presets and world
//!    projection.
//!
//! Every helper here is pure presentation: it reads [`Lot`] (and optionally
//! [`World`]) without mutating simulation state and composites over an existing
//! [`Canvas`] without altering static lot rendering.

use crate::camera::Camera;
use crate::canvas::{Canvas, clamp_depth, pack_rgb, quantize565, unpack_rgb};
use crate::depth::Depth;
use crate::light;
use crate::lot::{self, Lot};
use crate::{Error, Result};
use sims_content::Install;
use sims_formats::bitmap;
use sims_sim::World;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

mod lot_geometry;
mod raster;
mod roof;
mod roof_layer;
mod terrain;
#[cfg(test)]
mod tests;
mod water;

use lot_geometry::{
    corner_height, has_water_mask, is_inner_tile, is_pool_or_water_tile, ordered_pair,
    project_corner_vertex, rotate_fine_f32, sloped_tile_vertices, tile_has_any_wall,
    tile_has_blocking_object, tile_reference_height,
};
use raster::{
    draw_quad_outline, draw_vertex_brush_marker, raster_quad_blended, raster_roof_triangle,
};
pub use roof::{
    RoofCatalog, RoofPattern, RoofPitch, RoofPreviewConfig, RoofStats, RoofStyle,
    detect_roof_footprints, draw_roof_preview, draw_roof_preview_from_catalog, roof_daylight_cap,
};
use roof_layer::{draw_roof_layer, roof_sun_direction};
pub use terrain::{
    TerrainOverlay, TerrainPreviewPlan, TerrainPreviewTile, TerrainTarget, TerrainTileStatus,
    TerrainTool, draw_terrain_overlay, draw_terrain_preview, validate_terrain_overlay,
};
pub use water::{
    COPING_CORNER, COPING_EAST, COPING_NORTH, COPING_SOUTH, COPING_WEST, CopingTile, WaterAction,
    WaterOverlay, WaterPreviewPlan, WaterPreviewTile, WaterTileStatus, WaterTool,
    draw_water_overlay, draw_water_preview, validate_water_overlay,
};

/// Native world units per lot tile (`cRoofMeshFactory` `[0x6714e8] = 3.0`).
pub const TILE_WORLD_UNITS: f32 = 3.0;

/// Half-tile step in world units (`[0x666578] = 0.5` × `3.0`).
pub const HALF_TILE_WORLD_UNITS: f32 = 1.5;

/// Near-zoom vertical screen pixels per world unit:
/// `16` near-zoom pixels per terrain step, where 1 terrain step is
/// `3 / (2 * sqrt(6))` world units (`0x434df6`, `depth.rs:297`), yielding
/// `32 * sqrt(6) / 3 ≈ 26.12789` near-zoom pixels per world unit.
const NEAR_PX_PER_WORLD_UNIT: f32 = 26.127_89;

/// Maximum roof pitch slope accepted by `cRoofLayer::SetPitch` (`0x56f0e9`:
/// `[0x66657c] = 0.0`, `[0x66740c] = 2.0`).
pub const MAX_ROOF_SLOPE: f32 = 2.0;

/// Default roof pattern stem when a house specifies none or its pattern is
/// missing (`0x6ceabc` = `"r1_"`).
pub const DEFAULT_ROOF_PATTERN: &str = "r1_";

/// Pool and Water array IDs in `sims_sim::World::arrays` (matching
/// `sims-vm::build`).
const POOL_ARRAY_ID: u16 = 9;
const WATER_ARRAY_ID: u16 = 10;

/// Native maximum terrain corner height step (`cSimpleAltTool` -> `0x490f54`:
/// caps candidate vertex elevation at `0x40` = 64).
pub const MAX_TERRAIN_HEIGHT: u8 = 64;

/// Maximum slope delta across adjacent corners of a tile before terrain
/// lighting/clamping saturates (`grass.rs`: `-5..=5` slope table).
const MAX_TERRAIN_SLOPE_DELTA: i32 = 5;

/// Depth offset placed on translucent ground overlays so they sit strictly
/// nearer than floors (`+65`) and grass (`+80`) while still yielding to
/// standing walls and objects (`<= 0`).
const GROUND_OVERLAY_DEPTH_BIAS: i32 = 32;

/// Road and sidewalk floor IDs (`Build.iff` / `sims-ui::build`).
fn is_road_floor(floor_id: u16) -> bool {
    (9..=13).contains(&floor_id)
}

/// Statistics returned by overlay draw passes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverlayStats {
    pub tiles_drawn: usize,
    pub blocked_tiles: usize,
    pub pixels_written: usize,
}

// ============================================================================
// Shared Geometry, Validation & Rasterization Helpers
// ============================================================================

#[derive(Debug, Clone, Copy)]
struct ScreenVertex {
    x: f32,
    y: f32,
    z: f32,
}

#[derive(Debug, Clone, Copy)]
struct RoofVertex {
    sx: f32,
    sy: f32,
    z: f32,
    wx: f32,
    wy: f32,
    wz: f32,
    u: f32,
    v: f32,
}
