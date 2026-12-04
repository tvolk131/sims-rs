//! Terrain tiles and vertices, and planning elevation and grass edits.

use super::*;

pub(super) fn normalize_roof_stem(raw: &str) -> String {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".bmp") {
        trimmed[..trimmed.len() - 4].to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub(super) fn is_locked_tile(world: &World, x: usize, y: usize) -> bool {
    let idx = cell_index(x, y);
    world
        .arrays
        .get(&FLAGS_ARRAY[0])
        .filter(|a| a.stride == 1)
        .and_then(|a| a.data.get(idx).copied())
        .is_some_and(|bits| (bits & FLAG_LOCKED) != 0)
}

/// Whether tile `(x, y)` is currently a swimming pool tile (`Arry 9 < 16`).
pub fn is_pool_tile(world: &World, x: usize, y: usize) -> bool {
    if x >= FULL_SIZE || y >= FULL_SIZE {
        return false;
    }
    let idx = cell_index(x, y);
    world
        .arrays
        .get(&POOL_ARRAY)
        .filter(|a| a.stride == 1)
        .and_then(|a| a.data.get(idx).copied())
        .is_some_and(|v| v < 16)
}

/// Whether tile `(x, y)` is currently a pond/river water tile (`Arry 10 < 16`).
pub fn is_water_tile(world: &World, x: usize, y: usize) -> bool {
    if x >= FULL_SIZE || y >= FULL_SIZE {
        return false;
    }
    let idx = cell_index(x, y);
    world
        .arrays
        .get(&WATER_ARRAY)
        .filter(|a| a.stride == 1)
        .and_then(|a| a.data.get(idx).copied())
        .is_some_and(|v| v < 16)
}

pub(super) fn tile_has_any_wall(world: &World, x: usize, y: usize, level_idx: usize) -> bool {
    let active = usize::try_from(world.size).unwrap_or(0);
    let Some(walls) = world.arrays.get(&WALLS[level_idx]) else {
        return false;
    };
    if walls.stride != WALL_CELL || x >= active || y >= active {
        return false;
    }
    ExpandedWall::get(&walls.data, active, x, y).segments != 0
}

pub(super) fn tile_has_any_floor(world: &World, x: usize, y: usize, level_idx: usize) -> bool {
    let Some(floors) = world.arrays.get(&FLOORS[level_idx]) else {
        return false;
    };
    if floors.stride != 2 {
        return false;
    }
    read_floor(&floors.data, x, y) != 0
}

pub(super) fn tile_has_non_cursor_object(
    world: &World,
    x: usize,
    y: usize,
    level: Option<u8>,
) -> bool {
    let tx = x as i32;
    let ty = y as i32;
    for obj in world.objects.values() {
        if obj.guid == WALL_CURSOR_GUID || obj.guid == crate::buy::TILE_CURSOR_GUID {
            continue;
        }
        if !on_lot([obj.position[0], obj.position[1]]) {
            continue;
        }
        if let Some(lvl) = level
            && obj.position[2] != i32::from(lvl)
        {
            continue;
        }
        if (obj.position[0] >> 4) == tx && (obj.position[1] >> 4) == ty {
            return true;
        }
    }
    false
}

/// Checks whether a single ground tile `(x, y)` allows terrain elevation
/// changes (bounds, off-road, unlocked, no walls/floors/pool/water/objects).
/// The lock passes under the placement bypass `bypass` (`0x491642` calls
/// `0x4887a4` at `0x4918d5` and `0x4918fb`).
fn tile_allows_terrain_elevation(
    world: &World,
    x: usize,
    y: usize,
    allow_water: bool,
    bypass: bool,
) -> bool {
    if !buildable_tile(world, x, y, 1, bypass) {
        return false;
    }
    if is_pool_tile(world, x, y) || (!allow_water && is_water_tile(world, x, y)) {
        return false;
    }
    if tile_has_any_wall(world, x, y, 0)
        || tile_has_any_wall(world, x, y, 1)
        || tile_has_any_floor(world, x, y, 0)
        || tile_has_any_floor(world, x, y, 1)
    {
        return false;
    }
    !tile_has_non_cursor_object(world, x, y, None)
}

/// Reads the elevation (`u8` terrain steps) of grid vertex `(vx, vy)` from
/// `Arry 0` (`heights`), where tile `(tx, ty)` stores corners
/// `[SW(0,1), NW(0,0), NE(1,0), SE(1,1)]`.
pub fn terrain_vertex_height(world: &World, vx: usize, vy: usize) -> Option<u8> {
    let heights = world.arrays.get(&HEIGHTS_ARRAY)?;
    if heights.stride != 4 {
        return None;
    }
    read_vertex_height(&heights.data, vx, vy)
}

pub(super) fn read_vertex_height(heights: &[u8], vx: usize, vy: usize) -> Option<u8> {
    if vx < FULL_SIZE && vy < FULL_SIZE {
        return heights.get(cell_index(vx, vy) * 4 + 1).copied();
    }
    if vx == FULL_SIZE && vy < FULL_SIZE {
        return heights.get(cell_index(vx - 1, vy) * 4 + 2).copied();
    }
    if vx < FULL_SIZE && vy == FULL_SIZE {
        return heights.get(cell_index(vx, vy - 1) * 4).copied();
    }
    if vx == FULL_SIZE && vy == FULL_SIZE {
        return heights.get(cell_index(vx - 1, vy - 1) * 4 + 3).copied();
    }
    None
}

/// Writes `value` into every tile corner sharing vertex `(vx, vy)` in `heights`.
pub(super) fn write_vertex_height(heights: &mut [u8], vx: usize, vy: usize, value: u8) {
    if vx > 0 && vy > 0 && vx <= FULL_SIZE && vy <= FULL_SIZE {
        heights[cell_index(vx - 1, vy - 1) * 4 + 3] = value;
    }
    if vx < FULL_SIZE && vy > 0 && vy <= FULL_SIZE {
        heights[cell_index(vx, vy - 1) * 4] = value;
    }
    if vx > 0 && vy < FULL_SIZE && vx <= FULL_SIZE {
        heights[cell_index(vx - 1, vy) * 4 + 2] = value;
    }
    if vx < FULL_SIZE && vy < FULL_SIZE {
        heights[cell_index(vx, vy) * 4 + 1] = value;
    }
}

/// Whether grid vertex `(vx, vy)` can be raised, lowered, or leveled (all four
/// incident tiles are editable buildable land without roads, locks, walls,
/// floors, pools, water, or objects).
pub fn is_terrain_vertex_editable(world: &World, vx: usize, vy: usize) -> bool {
    is_terrain_vertex_editable_inner(world, vx, vy, false, false)
}

/// [`is_terrain_vertex_editable`], allowing pond water on the incident
/// tiles when `allow_water`, with the placement bypass `bypass`.
pub(super) fn is_terrain_vertex_editable_inner(
    world: &World,
    vx: usize,
    vy: usize,
    allow_water: bool,
    bypass: bool,
) -> bool {
    let active = usize::try_from(world.size).unwrap_or(0);
    if active < 4 || vx < 2 || vy < 2 || vx + 1 >= active || vy + 1 >= active {
        return false;
    }
    for (tx, ty) in [(vx - 1, vy - 1), (vx, vy - 1), (vx - 1, vy), (vx, vy)] {
        if !tile_allows_terrain_elevation(world, tx, ty, allow_water, bypass) {
            return false;
        }
    }
    true
}

/// Whether tile `(x, y)` can be painted with Grass or stripped to soil.
///
/// 1.91's grass paint (`0x4848ef`) tests only the view's inner bounds
/// (`0x484908` → `0x484a6e`) before it writes (`0x484981`, `0x48499c`): no
/// lock, so a locked tile takes grass with or without the placement
/// bypass. The road, pool, water and floor tests are the port's.
pub fn is_grass_tile_editable(world: &World, x: usize, y: usize) -> bool {
    buildable_tile(world, x, y, 1, true)
        && !is_pool_or_water_tile(world, x, y)
        && !tile_has_any_floor(world, x, y, 0)
}

pub(super) fn vertex_slope_ok(
    heights: &[u8],
    active: usize,
    vx: usize,
    vy: usize,
    new_h: u8,
) -> bool {
    let Some(cur_h) = read_vertex_height(heights, vx, vy) else {
        return false;
    };
    let neighbors = [
        (vx.checked_sub(1), Some(vy)),
        ((vx < active).then_some(vx + 1), Some(vy)),
        (Some(vx), vy.checked_sub(1)),
        (Some(vx), (vy < active).then_some(vy + 1)),
    ];
    for (nx, ny) in neighbors {
        let (Some(nx), Some(ny)) = (nx, ny) else {
            continue;
        };
        let Some(nh) = read_vertex_height(heights, nx, ny) else {
            continue;
        };
        let new_diff = new_h.abs_diff(nh);
        let old_diff = cur_h.abs_diff(nh);
        if new_diff > MAX_TERRAIN_SLOPE && new_diff > old_diff {
            return false;
        }
    }
    true
}

/// Plans a Terrain raise/lower/level or Grass restore/remove edit without
/// mutating `world`.
pub fn plan_terrain_edit(
    world: &World,
    start: [i32; 2],
    end: [i32; 2],
    mode: TerrainMode,
    prices: &ToolPrices,
) -> TerrainPlan {
    plan_terrain(world, [start, end], mode, prices, false)
}

/// [`plan_terrain_edit`] with the placement bypass `bypass`
/// (`move_objects`, `0x6e4ad4`): the vertex tiles' lock passes under it
/// (`0x4918d5`, `0x4918fb`); the terrain and object guards still run
/// (`0x4917a6..0x491887`, `0x49161b`).
pub(super) fn plan_terrain(
    world: &World,
    [start, end]: [[i32; 2]; 2],
    mode: TerrainMode,
    prices: &ToolPrices,
    bypass: bool,
) -> TerrainPlan {
    let active = usize::try_from(world.size).unwrap_or(0);
    let empty = TerrainPlan {
        mode,
        height_changes: Vec::new(),
        grass_changes: Vec::new(),
        net_cost: 0,
        valid: false,
        affordable: true,
    };
    if active < 4 {
        return empty;
    }

    match mode {
        TerrainMode::RestoreGrass | TerrainMode::RemoveGrass => {
            let Some(orig_grass) = world.arrays.get(&GRASS_ARRAY).filter(|a| a.stride == 1) else {
                return empty;
            };
            let target_grass = world
                .arrays
                .get(&TARGET_GRASS_ARRAY)
                .filter(|a| a.stride == 1);
            let min_x = start[0].min(end[0]).max(1);
            let max_x = start[0].max(end[0]).min(active as i32 - 2);
            let min_y = start[1].min(end[1]).max(1);
            let max_y = start[1].max(end[1]).min(active as i32 - 2);
            if min_x > max_x || min_y > max_y {
                return empty;
            }
            let funds = available_funds(world);
            let mut grass_changes = Vec::new();
            let mut net_cost = 0i32;
            let mut affordable = true;
            for x in min_x..=max_x {
                for y in min_y..=max_y {
                    let ux = x as usize;
                    let uy = y as usize;
                    if !is_grass_tile_editable(world, ux, uy) {
                        continue;
                    }
                    let idx = cell_index(ux, uy);
                    let cur = orig_grass.data[idx] as i8;
                    let next = match mode {
                        TerrainMode::RestoreGrass => {
                            let target = target_grass
                                .and_then(|t| t.data.get(idx).copied())
                                .map(|b| b as i8)
                                .unwrap_or(GRASS_RESTORED_VALUE);
                            let desired = GRASS_RESTORED_VALUE.max(target);
                            if cur >= desired {
                                continue;
                            }
                            desired
                        }
                        TerrainMode::RemoveGrass => {
                            if cur <= TERRAIN_DIRT_GRASS {
                                continue;
                            }
                            TERRAIN_DIRT_GRASS
                        }
                        _ => unreachable!(),
                    };
                    let step_cost = if mode == TerrainMode::RestoreGrass {
                        prices.grass.max(0)
                    } else {
                        0
                    };
                    if net_cost.saturating_add(step_cost) > funds {
                        affordable = false;
                        break;
                    }
                    net_cost = net_cost.saturating_add(step_cost);
                    grass_changes.push((idx, cur, next));
                }
                if !affordable {
                    break;
                }
            }
            let valid = !grass_changes.is_empty();
            TerrainPlan {
                mode,
                height_changes: Vec::new(),
                grass_changes,
                net_cost,
                valid,
                affordable: affordable && (net_cost <= 0 || net_cost <= funds),
            }
        }
        TerrainMode::Raise
        | TerrainMode::Lower
        | TerrainMode::Level
        | TerrainMode::LevelAverage => {
            let Some(orig_heights) = world.arrays.get(&HEIGHTS_ARRAY).filter(|a| a.stride == 4)
            else {
                return empty;
            };
            let min_x = start[0].min(end[0]).max(2);
            let max_x = start[0].max(end[0]).min(active as i32 - 2);
            let min_y = start[1].min(end[1]).max(2);
            let max_y = start[1].max(end[1]).min(active as i32 - 2);
            if min_x > max_x || min_y > max_y {
                return empty;
            }

            let mut heights_buf = orig_heights.data.clone();
            let mut editable = Vec::new();
            for vx in min_x..=max_x {
                for vy in min_y..=max_y {
                    let uvx = vx as usize;
                    let uvy = vy as usize;
                    if is_terrain_vertex_editable_inner(world, uvx, uvy, false, bypass) {
                        editable.push((uvx, uvy));
                    }
                }
            }
            if editable.is_empty() {
                return empty;
            }

            let mut changed_vertices = 0i32;
            match mode {
                TerrainMode::Raise | TerrainMode::Lower => {
                    for &(vx, vy) in &editable {
                        let Some(cur) = read_vertex_height(&heights_buf, vx, vy) else {
                            continue;
                        };
                        let next = if mode == TerrainMode::Raise {
                            cur.saturating_add(1)
                        } else {
                            cur.saturating_sub(1)
                        };
                        if next == cur || !vertex_slope_ok(&heights_buf, active, vx, vy, next) {
                            continue;
                        }
                        write_vertex_height(&mut heights_buf, vx, vy, next);
                        changed_vertices += 1;
                    }
                }
                TerrainMode::Level | TerrainMode::LevelAverage => {
                    let target_h = if mode == TerrainMode::Level {
                        let ax = start[0].clamp(0, active as i32) as usize;
                        let ay = start[1].clamp(0, active as i32) as usize;
                        let Some(h) = read_vertex_height(&orig_heights.data, ax, ay) else {
                            return empty;
                        };
                        h
                    } else {
                        let sum: u64 = editable
                            .iter()
                            .filter_map(|&(vx, vy)| {
                                read_vertex_height(&orig_heights.data, vx, vy).map(u64::from)
                            })
                            .sum();
                        let count = editable.len() as u64;
                        ((sum + count / 2) / count) as u8
                    };
                    let editable_set: BTreeSet<(usize, usize)> = editable.iter().copied().collect();
                    let mut lo: BTreeMap<(usize, usize), i32> = BTreeMap::new();
                    let mut hi: BTreeMap<(usize, usize), i32> = BTreeMap::new();
                    for &v in &editable {
                        lo.insert(v, 0);
                        hi.insert(v, i32::from(u8::MAX));
                    }
                    // Seed bounds from fixed (non-editable) neighbors outside the drag rectangle.
                    let slope = i32::from(MAX_TERRAIN_SLOPE);
                    for &(vx, vy) in &editable {
                        let cur = i32::from(
                            read_vertex_height(&orig_heights.data, vx, vy).unwrap_or(target_h),
                        );
                        for (nx, ny) in [
                            (vx.checked_sub(1), Some(vy)),
                            ((vx < active).then_some(vx + 1), Some(vy)),
                            (Some(vx), vy.checked_sub(1)),
                            (Some(vx), (vy < active).then_some(vy + 1)),
                        ] {
                            let (Some(nx), Some(ny)) = (nx, ny) else {
                                continue;
                            };
                            if editable_set.contains(&(nx, ny)) {
                                continue;
                            }
                            if let Some(nh) = read_vertex_height(&orig_heights.data, nx, ny) {
                                let nh = i32::from(nh);
                                let allowed = slope.max((cur - nh).abs());
                                *lo.get_mut(&(vx, vy)).unwrap() = lo[&(vx, vy)].max(nh - allowed);
                                *hi.get_mut(&(vx, vy)).unwrap() = hi[&(vx, vy)].min(nh + allowed);
                            }
                        }
                    }
                    // Relax feasible intervals across internal edges of the editable set,
                    // using the same pre-existing slope allowance as fixed boundary edges
                    // so `cur` always remains feasible even across pre-existing cliffs.
                    let mut changed = true;
                    let mut guard = editable.len().saturating_add(1);
                    while changed && guard > 0 {
                        changed = false;
                        guard -= 1;
                        for &(vx, vy) in &editable {
                            let cur_v = i32::from(
                                read_vertex_height(&orig_heights.data, vx, vy).unwrap_or(target_h),
                            );
                            let mut cur_lo = lo[&(vx, vy)];
                            let mut cur_hi = hi[&(vx, vy)];
                            for (nx, ny) in [
                                (vx.checked_sub(1), Some(vy)),
                                ((vx < active).then_some(vx + 1), Some(vy)),
                                (Some(vx), vy.checked_sub(1)),
                                (Some(vx), (vy < active).then_some(vy + 1)),
                            ] {
                                let (Some(nx), Some(ny)) = (nx, ny) else {
                                    continue;
                                };
                                if !editable_set.contains(&(nx, ny)) {
                                    continue;
                                }
                                let cur_n = i32::from(
                                    read_vertex_height(&orig_heights.data, nx, ny)
                                        .unwrap_or(target_h),
                                );
                                let edge_limit = slope.max((cur_v - cur_n).abs());
                                let nlo = lo[&(nx, ny)] - edge_limit;
                                let nhi = hi[&(nx, ny)] + edge_limit;
                                if nlo > cur_lo {
                                    cur_lo = nlo;
                                    lo.insert((vx, vy), nlo);
                                    changed = true;
                                }
                                if nhi < cur_hi {
                                    cur_hi = nhi;
                                    hi.insert((vx, vy), nhi);
                                    changed = true;
                                }
                            }
                        }
                    }
                    for &(vx, vy) in &editable {
                        let Some(cur) = read_vertex_height(&orig_heights.data, vx, vy) else {
                            continue;
                        };
                        let v_lo = lo[&(vx, vy)];
                        let v_hi = hi[&(vx, vy)];
                        let next = if v_lo <= v_hi {
                            i32::from(target_h).clamp(v_lo, v_hi).clamp(0, 255) as u8
                        } else {
                            cur
                        };
                        if next != cur {
                            write_vertex_height(&mut heights_buf, vx, vy, next);
                            changed_vertices += 1;
                        }
                    }
                    // Final safety validation across every edge incident to an edited vertex:
                    // no edge may exceed MAX_TERRAIN_SLOPE unless it did not steepen beyond its
                    // original pre-existing difference.
                    let mut slope_valid = true;
                    'validate_edges: for &(vx, vy) in &editable {
                        let Some(orig_v) = read_vertex_height(&orig_heights.data, vx, vy) else {
                            continue;
                        };
                        let Some(new_v) = read_vertex_height(&heights_buf, vx, vy) else {
                            continue;
                        };
                        for (nx, ny) in [
                            (vx.checked_sub(1), Some(vy)),
                            ((vx < active).then_some(vx + 1), Some(vy)),
                            (Some(vx), vy.checked_sub(1)),
                            (Some(vx), (vy < active).then_some(vy + 1)),
                        ] {
                            let (Some(nx), Some(ny)) = (nx, ny) else {
                                continue;
                            };
                            let (Some(orig_n), Some(new_n)) = (
                                read_vertex_height(&orig_heights.data, nx, ny),
                                read_vertex_height(&heights_buf, nx, ny),
                            ) else {
                                continue;
                            };
                            let old_diff = orig_v.abs_diff(orig_n);
                            let new_diff = new_v.abs_diff(new_n);
                            if new_diff > MAX_TERRAIN_SLOPE && new_diff > old_diff {
                                slope_valid = false;
                                break 'validate_edges;
                            }
                        }
                    }
                    if !slope_valid {
                        return empty;
                    }
                }
                TerrainMode::RestoreGrass | TerrainMode::RemoveGrass => unreachable!(),
            }

            let mut height_changes = Vec::new();
            let mut disturbed_tiles = Vec::new();
            for idx in 0..(FULL_SIZE * FULL_SIZE) {
                let off = idx * 4;
                let before = [
                    orig_heights.data[off],
                    orig_heights.data[off + 1],
                    orig_heights.data[off + 2],
                    orig_heights.data[off + 3],
                ];
                let after = [
                    heights_buf[off],
                    heights_buf[off + 1],
                    heights_buf[off + 2],
                    heights_buf[off + 3],
                ];
                if before != after {
                    height_changes.push((idx, before, after));
                    disturbed_tiles.push(idx);
                }
            }
            let mut grass_changes = Vec::new();
            if let Some(orig_grass) = world.arrays.get(&GRASS_ARRAY).filter(|a| a.stride == 1) {
                for idx in disturbed_tiles {
                    let cur = orig_grass.data[idx] as i8;
                    if cur > TERRAIN_DIRT_GRASS {
                        grass_changes.push((idx, cur, TERRAIN_DIRT_GRASS));
                    }
                }
            }

            let unit_price = match mode {
                TerrainMode::Raise => prices.terrain_raise.max(0),
                TerrainMode::Lower => prices.terrain_lower.max(0),
                TerrainMode::Level | TerrainMode::LevelAverage => prices.terrain_level.max(0),
                TerrainMode::RestoreGrass | TerrainMode::RemoveGrass => 0,
            };
            let net_cost = changed_vertices.saturating_mul(unit_price);
            let affordable = net_cost <= 0 || net_cost <= available_funds(world);
            TerrainPlan {
                mode,
                valid: !height_changes.is_empty(),
                height_changes,
                grass_changes,
                net_cost,
                affordable,
            }
        }
    }
}
