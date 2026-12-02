//! Lot queries and projection: corner heights, walls, water, blocking
//! objects and sloped tile vertices.

use super::*;

pub(super) fn ordered_pair(a: i32, b: i32) -> (i32, i32) {
    if a <= b { (a, b) } else { (b, a) }
}

pub(super) fn is_inner_tile(lot: &Lot, [x, y]: [i32; 2]) -> bool {
    x >= 1 && y >= 1 && x < lot.size as i32 - 1 && y < lot.size as i32 - 1
}

/// Reads the terrain height (in steps) at lot corner `[cx, cy]` in `0..=size`,
/// matching `Painter::corner_elevation` (`scene.rs:797`).
pub(super) fn corner_height(lot: &Lot, [cx, cy]: [i32; 2]) -> u8 {
    let last = lot.size as i32 - 1;
    let tx = cx.clamp(0, last);
    let ty = cy.clamp(0, last);
    let h = lot.heights[Lot::cell(tx as usize, ty as usize)];
    let idx = match (cx - tx, cy - ty) {
        (0, 1) => 0,
        (0, 0) => 1,
        (1, 0) => 2,
        _ => 3,
    };
    h[idx]
}

pub(super) fn tile_reference_height(lot: &Lot, [x, y]: [i32; 2]) -> u8 {
    let last = lot.size as i32 - 1;
    let tx = x.clamp(0, last) as usize;
    let ty = y.clamp(0, last) as usize;
    lot.heights[Lot::cell(tx, ty)][1]
}

pub(super) fn tile_has_any_wall(lot: &Lot, [x, y]: [i32; 2]) -> bool {
    if !lot.contains(x, y) {
        return false;
    }
    let cell = Lot::cell(x as usize, y as usize);
    if lot.levels[0].walls[cell].segments != 0 {
        return true;
    }
    // Check neighbor shared east/south edges (`WEST` on `x + 1`, `NORTH` on `y + 1`).
    if lot.contains(x + 1, y)
        && lot.levels[0].walls[Lot::cell((x + 1) as usize, y as usize)].segments & lot::WEST != 0
    {
        return true;
    }
    if lot.contains(x, y + 1)
        && lot.levels[0].walls[Lot::cell(x as usize, (y + 1) as usize)].segments & lot::NORTH != 0
    {
        return true;
    }
    false
}

/// Returns true when `world`'s pool (`Arry 9`) or water (`Arry 10`) array marks
/// tile `(tx, ty)` as excavated water/pool: native `cPoolLayer`/`cWaterLayer`
/// stores `0..16` (4-bit neighbor mask) for wet tiles and `0xFF` (`>= 16`) for
/// dry land (matching `sims-vm::build::is_pool_or_water_tile`).
pub(super) fn has_water_mask(world: &World, array_id: u16, tx: usize, ty: usize) -> bool {
    let Some(arr) = world.arrays.get(&array_id) else {
        return false;
    };
    arr.stride == 1
        && arr
            .cell(tx, ty)
            .and_then(|bytes| bytes.first().copied())
            .is_some_and(|v| v < 16)
}

pub(super) fn is_pool_or_water_tile(world: &World, tx: usize, ty: usize) -> bool {
    has_water_mask(world, POOL_ARRAY_ID, tx, ty) || has_water_mask(world, WATER_ARRAY_ID, tx, ty)
}

pub(super) fn tile_has_blocking_object(world: &World, [tx, ty]: [i32; 2]) -> bool {
    world.objects.values().any(|o| {
        o.position[2] == 1
            && o.position[0] >= 0
            && o.position[1] >= 0
            && o.position[0] >> 4 == tx
            && o.position[1] >> 4 == ty
    })
}

pub(super) fn rotate_corner(rotation: u8, [x, y]: [i32; 2]) -> [i32; 2] {
    let m = lot::FULL as i32;
    match rotation & 3 {
        1 => [m - y, x],
        2 => [m - x, m - y],
        3 => [y, m - x],
        _ => [x, y],
    }
}

pub(super) fn rotate_fine_f32(rotation: u8, [x, y]: [f32; 2]) -> [f32; 2] {
    let m = (lot::FULL * 16) as f32;
    match rotation & 3 {
        1 => [m - y, x],
        2 => [m - x, m - y],
        3 => [y, m - x],
        _ => [x, y],
    }
}

pub(super) fn project_corner_vertex(
    camera: &Camera,
    depth: &Depth,
    corner: [i32; 2],
    elev_near: f32,
    level: i32,
    depth_bias: i32,
) -> ScreenVertex {
    let view = rotate_corner(camera.rotation, corner);
    let fine = [view[0] as f32 * 16.0, view[1] as f32 * 16.0];
    let [x, y] = camera.project_fine_f32(fine, level, elev_near);
    let z = depth.point(fine, elev_near, level) + depth_bias as f32;
    ScreenVertex { x, y, z }
}

/// Returns the 4 projected vertices of lot tile `[tx, ty]` in order
/// `[(tx, ty), (tx + 1, ty), (tx + 1, ty + 1), (tx, ty + 1)]`.
///
/// Clamps each vertex's depth to sit just in front of the tile's constant
/// grass depth (`depth.grass(view_top, top_h) - 1`, `scene.rs:2246`) so steep
/// 5-step slopes never self-occlude their own overlay while preserving
/// foreground occlusion by standing walls and objects.
pub(super) fn sloped_tile_vertices(
    lot: &Lot,
    camera: &Camera,
    depth: &Depth,
    [tx, ty]: [i32; 2],
    depth_bias: i32,
) -> [ScreenVertex; 4] {
    let h = lot.heights[Lot::cell(tx as usize, ty as usize)];
    // Native height corner order (`scene.rs:798`):
    // h[0]=(0,1), h[1]=(0,0), h[2]=(1,0), h[3]=(1,1)
    let corner_pairs = [
        ([tx, ty], h[1]),
        ([tx + 1, ty], h[2]),
        ([tx + 1, ty + 1], h[3]),
        ([tx, ty + 1], h[0]),
    ];
    let (top_corner, top_h) = corner_pairs
        .into_iter()
        .min_by_key(|&(c, _)| {
            let v = rotate_corner(camera.rotation, c);
            v[0] + v[1]
        })
        .unwrap_or(([tx, ty], h[1]));
    let max_surface_z =
        (depth.grass(rotate_corner(camera.rotation, top_corner), i32::from(top_h)) - 1) as f32;
    corner_pairs.map(|(corner, ch)| {
        let mut v =
            project_corner_vertex(camera, depth, corner, f32::from(ch) * 16.0, 1, depth_bias);
        v.z = v.z.min(max_surface_z);
        v
    })
}
