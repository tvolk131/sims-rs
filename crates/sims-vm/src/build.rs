//! Build Mode simulation operations: `"Wall Cursor"` (`0x00000439`,
//! `0x48b68b` / `0x48a66a` / `0x48a6e5`), wall drag placement, Shift room-box,
//! and Ctrl demolition (`cNewWallTool` / `WallUndoable` `0x48af6f`..`0x496931`),
//! floor tile placement, drag rectangle, Shift room-fill, split-diagonal halves,
//! and Ctrl removal (`cNewFloorTool` / `FloorUndoable` `0x4881e6`..`0x4899d5`),
//! wallpaper face application, drag, Shift room-fill, and Ctrl stripping
//! (`cNewWallpaperTool` / `WallpaperUndoable` `0x48a08d`..`0x4939c0`),
//! terrain elevation, leveling, and grass restoration (`cNewTerrainTool`,
//! `GameData/Build.iff STR# 128`), pond water painting/removal and swimming
//! pool digging/demolition (`Arry 9` / `Arry 10`, `STR# 133`), roof pattern and
//! pitch switching (`HOUS 0` / `GameData/Roofs/*.bmp`), Architecture budget
//! accounting (`0x46d91c` category 7), and Build Mode Undo/Redo (`0x4932fa`,
//! `0x493338`).

use crate::Program;
use crate::boot::{HistoryKind, Lot, OrderError};
use crate::buy::{BuyActionKind, BuyPurchase, available_funds};
use crate::fault::{Fault, Trap};
use crate::interpreter::{Interpreter, Stream};
use crate::placement::{Definitions, Place, on_lot};
use crate::primitives::budget::spend;
use sims_content::Catalog;
use sims_formats::lot::{Array, HouseView};
use sims_sim::World;
use sims_sim::load::{ExpandedWall, FLOORS, WALLS};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

mod commit;
mod cursor;
mod floors;
mod geometry;
mod history;
mod land_commit;
mod land_diffs;
mod lot_plans;
mod pools_roofs;
mod preview;
mod support;
mod terrain;
#[cfg(test)]
mod tests;
mod types;
mod wallpaper;
mod walls;
mod water;

use commit::{apply_cell_diffs, cell_diffs_match};
pub use floors::plan_floor_edit;
use geometry::{cell_index, read_floor, write_floor};
pub use geometry::{
    snap_wall_corner, snap_wall_corner_in_view, snap_wall_corner_turned, wall_cursor_fine,
    wall_line_segments, wall_room_box_segments, wallpaper_cursor_facing, wallpaper_cursor_fine,
};
use land_diffs::{
    apply_byte_array_diffs, apply_roof_meta_raw, apply_terrain_diffs, byte_array_diffs_match,
    pool_changes_allowed, roof_meta_matches, terrain_changes_allowed, terrain_diffs_match,
    terrain_diffs_match_for_history, water_changes_allowed,
};
use pools_roofs::{
    LandChecks, land_tile_open, pool_drag_still_plans, pool_restore_open, tile_flat_elevation,
    tile_supports_pool_demolish, tile_supports_pool_dig,
};
pub use pools_roofs::{
    plan_pool_edit, plan_roof_edit, plan_roof_edit_with_base, plan_roof_pattern,
    plan_roof_pattern_with_base, plan_roof_pitch, plan_roof_pitch_with_base, roof_state,
    roof_state_with_base,
};
pub use preview::{
    preview_floor_on_world, preview_pool_on_world, preview_roof_on_world, preview_terrain_on_world,
    preview_wall_on_world, preview_wallpaper_on_world, preview_water_on_world,
};
use support::{
    PORTAL_WALL_STYLES, buildable_tile, camera_face, cardinal_wall_blocked_by_objects,
    cardinal_wall_demolish_blocked_by_objects, is_flat_tile, is_pool_or_water_tile,
    locked_for_build, object_definition_type, tile_has_blocking_object, tile_objects,
    tile_objects_allow_floor_lay, tile_objects_allow_floor_remove, tile_supports_build,
    tile_supports_wall_segment, wall_occupied, wall_tiles_buildable, wall_tool_portal,
};
pub use support::{WallPress, is_buildable_tile, wall_press_at};
pub use terrain::{
    is_grass_tile_editable, is_pool_tile, is_terrain_vertex_editable, is_water_tile,
    plan_terrain_edit, terrain_vertex_height,
};
use terrain::{
    is_locked_tile, is_terrain_vertex_editable_inner, normalize_roof_stem, read_vertex_height,
    tile_has_any_floor, tile_has_any_wall, tile_has_non_cursor_object, vertex_slope_ok,
    write_vertex_height,
};
pub use types::{
    BuildHistory, BuildPrices, FloorDragMode, FloorPlan, PoolMode, PoolPlan, RoofPitch, RoofPlan,
    RoofState, TerrainMode, TerrainPlan, ToolPrices, WallCursor, WallDragMode, WallFace, WallPlan,
    WallSegment, WallStyle, WallpaperDragMode, WallpaperPlan, WaterMode, WaterPlan, build_refund,
    wall_segment_refund,
};
use wallpaper::{diagonal_side_to_triangle, diagonal_triangle_to_side};
pub use wallpaper::{plan_wallpaper_edit, room_wallpaper_faces};
pub use walls::{
    plan_wall_drag, plan_wall_drag_in_view, plan_wall_drag_with_catalog,
    plan_wall_drag_with_definitions,
};
pub use water::plan_water_edit;
use water::{
    recompute_water_pool_masks_around, tile_supports_water_paint, tile_supports_water_remove,
    water_drag_still_plans,
};

/// The `"Wall Cursor"` object GUID looked up by name (`0x43ab8f`) in
/// `cNewWallTool::Activate` (`0x48b68b`) and `cNewWallpaperTool::Activate`
/// (`0x48a66a`).
pub const WALL_CURSOR_GUID: u32 = 0x0000_0439;

/// Budget category 7: Architecture (`0x4929fb` → `0x46d91c`, `sim_storage +0x1a0`).
pub const ARCHITECTURE_BUDGET: u8 = 7;

/// Floor ID indicating a tile split by a diagonal wall (`0x10` or `0x20`).
pub const SPLIT_FLOOR_ID: u16 = 255;

/// Side of the lot's full 64×64 arrays.
const FULL_SIZE: usize = 64;
const WALL_CELL: usize = 14;
const HEIGHTS_ARRAY: u16 = 0;
/// Lot grass array (`Arry 6`, signed `i8` per tile, `sims-sim/src/grass.rs`).
pub const GRASS_ARRAY: u16 = 6;
/// Lot target grass array (`Arry 7`, signed `i8` per tile, `sims-sim/src/grass.rs`).
pub const TARGET_GRASS_ARRAY: u16 = 7;
const FLAGS_ARRAY: [u16; 2] = [8, 108];
const FLAG_BUILDABLE: u8 = 1;
/// Tile flag `0x20` (`Arry 8`): locked terrain/river/road border that Build
/// Mode tools must not alter (`0x42737e`, `House08`/`House10` river tiles).
pub const FLAG_LOCKED: u8 = 0x20;
const POOL_ARRAY: u16 = 9;
const WATER_ARRAY: u16 = 10;
/// Sentinel array ID (`"rf"`) persisted inside [`World::arrays`] to carry
/// edited roof pitch (`f32` LE) and roof pattern stem across `World::clone`
/// and `Lot::save()`/`Lot::restore()` without altering load hashes when unread.
pub const ROOF_META_ARRAY: u16 = 0x7266;

/// Maximum orthogonal height difference between adjacent terrain vertices
/// enforced by Terrain and Pond editing tools (matching `sims-render/src/grass.rs`
/// `[-5, 5]` sun-shading slope table at `0x4c47f7`).
pub const MAX_TERRAIN_SLOPE: u8 = 5;
/// Bare dirt grass value written to `Arry 6` when terrain elevation changes
/// or grass is removed with Ctrl (`< SPARSE = -73` in `sims-render/src/grass.rs`).
pub const TERRAIN_DIRT_GRASS: i8 = -100;
/// Lush restored grass value written to `Arry 6` by the Grass tool
/// (`> DENSE = 85` in `sims-render/src/grass.rs`).
pub const GRASS_RESTORED_VALUE: i8 = 100;

/// Default Complete Collection 1.91 Terrain/Grass/Pool/Water tool prices
/// (`GameData/Build.iff STR# 128` and `STR# 133`).
pub const DEFAULT_TERRAIN_PRICE: i32 = 1;
pub const DEFAULT_GRASS_PRICE: i32 = 1;
pub const DEFAULT_POOL_PRICE: i32 = 75;
pub const DEFAULT_WATER_PRICE: i32 = 15;
/// Default base-game roof texture stem (`GameData/Roofs/r1_.bmp`).
pub const DEFAULT_ROOF_PATTERN: &str = "r1_";

/// Wall segment bitmasks (`ExpandedWall::segments`).
pub const WALL_WEST: u8 = 1;
pub const WALL_NORTH: u8 = 2;
pub const WALL_EAST: u8 = 4;
pub const WALL_SOUTH: u8 = 8;
pub const WALL_DESCENDING: u8 = 0x10;
pub const WALL_ASCENDING: u8 = 0x20;
