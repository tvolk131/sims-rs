//! Previewing a plan on a copy of the world.

use super::*;

/// Applies a [`WallPlan`], [`FloorPlan`], or [`WallpaperPlan`] to a cloned
/// [`World`] (or raw arrays) for live Build Mode rendering previews.
pub fn preview_wall_on_world(world: &mut World, plan: &WallPlan) {
    let _ = apply_cell_diffs(
        world,
        plan.level,
        &plan.wall_changes,
        &plan.floor_changes,
        true,
    );
}

pub fn preview_floor_on_world(world: &mut World, plan: &FloorPlan) {
    let _ = apply_cell_diffs(
        world,
        plan.level,
        &plan.wall_changes,
        &plan.floor_changes,
        true,
    );
}

pub fn preview_wallpaper_on_world(world: &mut World, plan: &WallpaperPlan) {
    let _ = apply_cell_diffs(world, plan.level, &plan.wall_changes, &[], true);
}

// ============================================================================
// Build Mode Part 2: Terrain, Water/Pond, Swimming Pool & Roof Style/Pitch
// ============================================================================

/// Applies a [`TerrainPlan`] to a cloned [`World`] for live preview rendering.
pub fn preview_terrain_on_world(world: &mut World, plan: &TerrainPlan) {
    let _ = apply_terrain_diffs(world, &plan.height_changes, &plan.grass_changes, true);
}

/// Applies a [`WaterPlan`] to a cloned [`World`] for live preview rendering.
pub fn preview_water_on_world(world: &mut World, plan: &WaterPlan) {
    let _ = apply_byte_array_diffs(
        world,
        WATER_ARRAY,
        &plan.water_changes,
        plan.created_water_array,
        true,
    );
    let _ = apply_terrain_diffs(world, &plan.height_changes, &plan.grass_changes, true);
}

/// Applies a [`PoolPlan`] to a cloned [`World`] for live preview rendering.
pub fn preview_pool_on_world(world: &mut World, plan: &PoolPlan) {
    let _ = apply_byte_array_diffs(
        world,
        POOL_ARRAY,
        &plan.pool_changes,
        plan.created_pool_array,
        true,
    );
}

/// Applies a [`RoofPlan`] to a cloned [`World`] for live preview rendering.
pub fn preview_roof_on_world(world: &mut World, plan: &RoofPlan) {
    if plan.valid {
        let raw = plan.after.encode();
        apply_roof_meta_raw(world, Some(&raw));
    }
}
