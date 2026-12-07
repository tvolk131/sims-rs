//! Pond masks, basins and planning water edits.

use super::*;

/// Recomputes the native 4-bit cardinal connectivity bitmask (`0x00..=0x0f`:
/// `N=1, W=2, S=4, E=8`) only for `edited_tiles` and their in-bounds cardinal
/// neighbors, preserving untouched distant cells (including `0x10` sentinels).
pub(super) fn recompute_water_pool_masks_around(
    buf: &mut [u8],
    active: usize,
    edited_tiles: &[(usize, usize)],
) {
    let limit = active.min(FULL_SIZE);
    let mut dirty = BTreeSet::new();
    for &(x, y) in edited_tiles {
        if x < limit && y < limit {
            dirty.insert((x, y));
            if y > 0 {
                dirty.insert((x, y - 1));
            }
            if x > 0 {
                dirty.insert((x - 1, y));
            }
            if y + 1 < limit {
                dirty.insert((x, y + 1));
            }
            if x + 1 < limit {
                dirty.insert((x + 1, y));
            }
        }
    }
    let snapshot: Vec<bool> = buf.iter().map(|&v| v < 16).collect();
    for (x, y) in dirty {
        let idx = cell_index(x, y);
        if !snapshot[idx] {
            continue;
        }
        let mut mask = 0u8;
        if y > 0 && snapshot[cell_index(x, y - 1)] {
            mask |= 0x01; // North
        }
        if x > 0 && snapshot[cell_index(x - 1, y)] {
            mask |= 0x02; // West
        }
        if y + 1 < limit && snapshot[cell_index(x, y + 1)] {
            mask |= 0x04; // South
        }
        if x + 1 < limit && snapshot[cell_index(x + 1, y)] {
            mask |= 0x08; // East
        }
        buf[idx] = mask;
    }
}

fn vertex_borders_water(water_buf: &[u8], active: usize, vx: usize, vy: usize) -> bool {
    let limit = active.min(FULL_SIZE);
    let candidates = [
        (vx.checked_sub(1), vy.checked_sub(1)),
        ((vx < limit).then_some(vx), vy.checked_sub(1)),
        (vx.checked_sub(1), (vy < limit).then_some(vy)),
        ((vx < limit).then_some(vx), (vy < limit).then_some(vy)),
    ];
    candidates.into_iter().any(|(tx, ty)| {
        let (Some(tx), Some(ty)) = (tx, ty) else {
            return false;
        };
        tx < limit && ty < limit && water_buf[cell_index(tx, ty)] < 16
    })
}

fn fill_removed_pond_basin(
    world: &World,
    orig_heights: &[u8],
    heights_buf: &mut [u8],
    water_buf: &[u8],
    active: usize,
    candidate_vertices: &BTreeSet<(usize, usize)>,
) {
    let fillable: BTreeSet<(usize, usize)> = candidate_vertices
        .iter()
        .copied()
        .filter(|&(vx, vy)| {
            is_terrain_vertex_editable_inner(world, vx, vy, true, false)
                && !vertex_borders_water(water_buf, active, vx, vy)
        })
        .collect();
    if fillable.is_empty() {
        return;
    }
    let mut visited = BTreeSet::new();
    let slope = i32::from(MAX_TERRAIN_SLOPE);
    for &seed in &fillable {
        if visited.contains(&seed) {
            continue;
        }
        let mut comp = Vec::new();
        let mut queue = vec![seed];
        visited.insert(seed);
        while let Some((vx, vy)) = queue.pop() {
            comp.push((vx, vy));
            for (nx, ny) in [
                (vx.checked_sub(1), Some(vy)),
                ((vx < active).then_some(vx + 1), Some(vy)),
                (Some(vx), vy.checked_sub(1)),
                (Some(vx), (vy < active).then_some(vy + 1)),
            ] {
                let (Some(nx), Some(ny)) = (nx, ny) else {
                    continue;
                };
                if fillable.contains(&(nx, ny)) && visited.insert((nx, ny)) {
                    queue.push((nx, ny));
                }
            }
        }
        let comp_set: BTreeSet<(usize, usize)> = comp.iter().copied().collect();
        // Collect surrounding dry bank perimeter vertices (not in this fillable
        // component and not bordering surviving water).
        let mut bank_vertices = BTreeSet::new();
        for &(vx, vy) in &comp {
            for (nx, ny) in [
                (vx.checked_sub(1), Some(vy)),
                ((vx < active).then_some(vx + 1), Some(vy)),
                (Some(vx), vy.checked_sub(1)),
                (Some(vx), (vy < active).then_some(vy + 1)),
            ] {
                let (Some(nx), Some(ny)) = (nx, ny) else {
                    continue;
                };
                if !comp_set.contains(&(nx, ny))
                    && !vertex_borders_water(water_buf, active, nx, ny)
                    && read_vertex_height(orig_heights, nx, ny).is_some()
                {
                    bank_vertices.insert((nx, ny));
                }
            }
        }
        if bank_vertices.is_empty() {
            continue;
        }
        let bank_sum: u32 = bank_vertices
            .iter()
            .filter_map(|&(nx, ny)| read_vertex_height(orig_heights, nx, ny).map(u32::from))
            .sum();
        let bank_count = bank_vertices.len() as u32;
        let Some(bank_target) = (bank_sum + bank_count / 2).checked_div(bank_count) else {
            continue;
        };
        let bank_target = bank_target as u8;

        // Compute slope-feasible bounds [lo, hi] against all pinned neighbors
        // (including protected vertices and vertices bordering surviving water).
        let mut lo: BTreeMap<(usize, usize), i32> = BTreeMap::new();
        let mut hi: BTreeMap<(usize, usize), i32> = BTreeMap::new();
        for &v in &comp {
            lo.insert(v, 0);
            hi.insert(v, i32::from(u8::MAX));
        }
        for &(vx, vy) in &comp {
            let cur = i32::from(read_vertex_height(orig_heights, vx, vy).unwrap_or(bank_target));
            for (nx, ny) in [
                (vx.checked_sub(1), Some(vy)),
                ((vx < active).then_some(vx + 1), Some(vy)),
                (Some(vx), vy.checked_sub(1)),
                (Some(vx), (vy < active).then_some(vy + 1)),
            ] {
                let (Some(nx), Some(ny)) = (nx, ny) else {
                    continue;
                };
                if comp_set.contains(&(nx, ny)) {
                    continue;
                }
                if let Some(nh) = read_vertex_height(orig_heights, nx, ny) {
                    let nh = i32::from(nh);
                    let allowed = slope.max((cur - nh).abs());
                    *lo.get_mut(&(vx, vy)).unwrap() = lo[&(vx, vy)].max(nh - allowed);
                    *hi.get_mut(&(vx, vy)).unwrap() = hi[&(vx, vy)].min(nh + allowed);
                }
            }
        }
        let mut changed = true;
        let mut guard = comp.len().saturating_add(1);
        while changed && guard > 0 {
            changed = false;
            guard -= 1;
            for &(vx, vy) in &comp {
                let cur_v =
                    i32::from(read_vertex_height(orig_heights, vx, vy).unwrap_or(bank_target));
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
                    if !comp_set.contains(&(nx, ny)) {
                        continue;
                    }
                    let cur_n =
                        i32::from(read_vertex_height(orig_heights, nx, ny).unwrap_or(bank_target));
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
        for &(vx, vy) in &comp {
            let Some(cur) = read_vertex_height(orig_heights, vx, vy) else {
                continue;
            };
            if bank_target <= cur {
                continue;
            }
            let v_lo = lo[&(vx, vy)];
            let v_hi = hi[&(vx, vy)];
            let next = if v_lo <= v_hi {
                i32::from(bank_target).clamp(v_lo, v_hi).clamp(0, 255) as u8
            } else {
                cur
            };
            if next > cur {
                write_vertex_height(heights_buf, vx, vy, next);
            }
        }
    }
}

pub(super) fn tile_supports_water_paint(
    world: &World,
    x: usize,
    y: usize,
    checks: LandChecks<'_>,
) -> bool {
    land_tile_open(world, x, y, checks.bypass)
        && !is_pool_tile(world, x, y)
        && !tile_has_any_wall(world, x, y, 0)
        && !tile_has_any_wall(world, x, y, 1)
        && !tile_has_any_floor(world, x, y, 0)
        && !tile_has_non_cursor_object(world, x, y, Some(1))
}

/// Whether Water removal (`0x498127`) accepts tile `(x, y)` of its
/// rectangle; a refused tile refuses the whole drag, and 1.91 asks every
/// tile, dry ones included (`0x4981dc..0x4982f3`):
///
/// 1. [`land_tile_open`] (`0x49820e..0x498265`, message 1).
/// 2. Nothing on the tile's ground grid (`0x498297` → `0x43f331`, refused
///    at `0x4982a2..0x4982a4` when the walk has a head): any object
///    refuses, in use or not, with message `0x2d` for a pool fixture
///    (build type 7) and `0x23` for anything else (`0x4982c9..0x4982df`).
///    No `CanDelete`, no swimmer search, and the placement bypass does not
///    lift it.
pub(super) fn tile_supports_water_remove(
    world: &World,
    x: usize,
    y: usize,
    checks: LandChecks<'_>,
) -> bool {
    land_tile_open(world, x, y, checks.bypass) && tile_objects(world, x, y, 1).is_empty()
}

/// Plans painting or Ctrl-removing pond water tiles (`Arry 10`) with native
/// Complete Collection 1.91 connectivity masks and basin terrain depression.
pub fn plan_water_edit(
    world: &World,
    start_tile: [i32; 2],
    end_tile: [i32; 2],
    mode: WaterMode,
    prices: &ToolPrices,
) -> WaterPlan {
    plan_water(
        world,
        [start_tile, end_tile],
        mode,
        prices,
        LandChecks::default(),
    )
}

/// [`plan_water_edit`] with `checks`, of which Water reads only the
/// placement bypass. Every tile of the rectangle passes the tile gate
/// ([`land_tile_open`]), and on removal the object test
/// ([`tile_supports_water_remove`]), before the planner skips the ones the
/// edit leaves as they are (`0x4981dc`, `0x4983e0`).
pub(super) fn plan_water(
    world: &World,
    rect: [[i32; 2]; 2],
    mode: WaterMode,
    prices: &ToolPrices,
    checks: LandChecks<'_>,
) -> WaterPlan {
    water_drag(world, rect, mode, prices, checks).unwrap_or(WaterPlan {
        mode,
        drag: rect,
        water_changes: Vec::new(),
        height_changes: Vec::new(),
        grass_changes: Vec::new(),
        created_water_array: false,
        net_cost: 0,
        valid: false,
        affordable: true,
    })
}

/// Whether the Water validator refuses the drag `rect` outright (paint
/// `0x498310`, remove `0x498127`), as against a drag it accepts that
/// changes no tile, which [`plan_water`] also calls invalid. The press runs
/// this check on its own tile and starts no drag when it refuses
/// (`0x4978d4..0x4978f3`, `0x4978f8..0x497909`). Funds are not part of
/// it: a paint's cost is the plan's `affordable`.
pub(super) fn water_drag_refused(
    world: &World,
    rect: [[i32; 2]; 2],
    mode: WaterMode,
    checks: LandChecks<'_>,
) -> bool {
    water_drag(world, rect, mode, &ToolPrices::default(), checks).is_none()
}

/// Whether `plan`'s whole drag still plans as it did on `world` now, under
/// `checks`: the validator ([`water_drag`]) accepts every tile of
/// `plan.drag` again (the tile gate, and on removal the object test on
/// dry tiles too), and the walk makes the same `Arry 10`, height and grass
/// changes. The commit runs this so that a plan made earlier cannot commit
/// over a tile of its drag it leaves as it is whose lock now refuses it
/// without the bypass, or a removal over a tile that has since taken an
/// object, nor over changes another edit has made stale (a basin vertex
/// pinned at planning and free now, say).
pub(super) fn water_drag_still_plans(
    world: &World,
    plan: &WaterPlan,
    checks: LandChecks<'_>,
) -> bool {
    water_drag(world, plan.drag, plan.mode, &ToolPrices::default(), checks).is_some_and(|fresh| {
        fresh.valid
            && fresh.water_changes == plan.water_changes
            && fresh.height_changes == plan.height_changes
            && fresh.grass_changes == plan.grass_changes
            && fresh.created_water_array == plan.created_water_array
    })
}

/// [`plan_water`]'s walk: `None` when the validator refuses the drag, and
/// a plan that is not `valid` when it accepts a drag that changes nothing.
fn water_drag(
    world: &World,
    rect: [[i32; 2]; 2],
    mode: WaterMode,
    prices: &ToolPrices,
    checks: LandChecks<'_>,
) -> Option<WaterPlan> {
    let [start_tile, end_tile] = rect;
    let active = usize::try_from(world.size).unwrap_or(0);
    let empty = WaterPlan {
        mode,
        drag: rect,
        water_changes: Vec::new(),
        height_changes: Vec::new(),
        grass_changes: Vec::new(),
        created_water_array: false,
        net_cost: 0,
        valid: false,
        affordable: true,
    };
    if active < 4 {
        return None;
    }
    let max_valid = active as i32 - 2;
    let min_x = start_tile[0].min(end_tile[0]);
    let max_x = start_tile[0].max(end_tile[0]);
    let min_y = start_tile[1].min(end_tile[1]);
    let max_y = start_tile[1].max(end_tile[1]);
    if min_x < 1
        || min_y < 1
        || max_x > max_valid
        || max_y > max_valid
        || min_x > max_x
        || min_y > max_y
    {
        return None;
    }

    let created_water_array = !world.arrays.contains_key(&WATER_ARRAY);
    let orig_water: Vec<u8> = match world.arrays.get(&WATER_ARRAY) {
        Some(a) if a.stride == 1 && a.data.len() == FULL_SIZE * FULL_SIZE => a.data.clone(),
        Some(_) => return None,
        None => vec![0xff; FULL_SIZE * FULL_SIZE],
    };
    let mut water_buf = orig_water.clone();
    let mut changed_tiles = Vec::new();

    for x in min_x..=max_x {
        for y in min_y..=max_y {
            let ux = x as usize;
            let uy = y as usize;
            let idx = cell_index(ux, uy);
            let is_wet = orig_water[idx] < 16;
            if !land_tile_open(world, ux, uy, checks.bypass) {
                return None;
            }
            match mode {
                WaterMode::Paint => {
                    if is_wet {
                        continue;
                    }
                    if !tile_supports_water_paint(world, ux, uy, checks) {
                        return None;
                    }
                    water_buf[idx] = 0;
                    changed_tiles.push((ux, uy));
                }
                WaterMode::Remove => {
                    if !tile_supports_water_remove(world, ux, uy, checks) {
                        return None;
                    }
                    if !is_wet {
                        continue;
                    }
                    water_buf[idx] = 0xff;
                    changed_tiles.push((ux, uy));
                }
            }
        }
    }

    if changed_tiles.is_empty() {
        return Some(empty);
    }

    recompute_water_pool_masks_around(&mut water_buf, active, &changed_tiles);

    let mut water_changes = Vec::new();
    for idx in 0..(FULL_SIZE * FULL_SIZE) {
        if orig_water[idx] != water_buf[idx] {
            water_changes.push((idx, orig_water[idx], water_buf[idx]));
        }
    }

    // Depress mutable basin vertices on Paint, or fill removed basin from the
    // surrounding dry bank on Remove (while pinning protected & wet-bordering
    // vertices).
    let mut height_changes = Vec::new();
    let mut grass_changes = Vec::new();
    // The walk reads every cell of both arrays, so one shorter than the
    // full grid counts as absent rather than panicking (a commit re-walks a
    // plan against whatever world it is given).
    if let Some(orig_heights) = world
        .arrays
        .get(&HEIGHTS_ARRAY)
        .filter(|a| a.stride == 4 && a.data.len() >= FULL_SIZE * FULL_SIZE * 4)
    {
        let mut heights_buf = orig_heights.data.clone();
        let mut candidate_vertices = BTreeSet::new();
        for &(tx, ty) in &changed_tiles {
            for (vx, vy) in [(tx, ty), (tx + 1, ty), (tx, ty + 1), (tx + 1, ty + 1)] {
                candidate_vertices.insert((vx, vy));
            }
        }
        match mode {
            WaterMode::Paint => {
                for (vx, vy) in candidate_vertices {
                    if !is_terrain_vertex_editable_inner(world, vx, vy, true, false) {
                        continue;
                    }
                    let Some(cur) = read_vertex_height(&heights_buf, vx, vy) else {
                        continue;
                    };
                    let next = cur.saturating_sub(1);
                    if next != cur && vertex_slope_ok(&heights_buf, active, vx, vy, next) {
                        write_vertex_height(&mut heights_buf, vx, vy, next);
                    }
                }
            }
            WaterMode::Remove => {
                fill_removed_pond_basin(
                    world,
                    &orig_heights.data,
                    &mut heights_buf,
                    &water_buf,
                    active,
                    &candidate_vertices,
                );
            }
        }
        let mut disturbed = Vec::new();
        for idx in 0..(FULL_SIZE * FULL_SIZE) {
            let off = idx * 4;
            let b = [
                orig_heights.data[off],
                orig_heights.data[off + 1],
                orig_heights.data[off + 2],
                orig_heights.data[off + 3],
            ];
            let a = [
                heights_buf[off],
                heights_buf[off + 1],
                heights_buf[off + 2],
                heights_buf[off + 3],
            ];
            if b != a {
                height_changes.push((idx, b, a));
                disturbed.push(idx);
            }
        }
        if let Some(orig_grass) = world
            .arrays
            .get(&GRASS_ARRAY)
            .filter(|a| a.stride == 1 && a.data.len() >= FULL_SIZE * FULL_SIZE)
        {
            for idx in disturbed {
                let cur = orig_grass.data[idx] as i8;
                if cur > TERRAIN_DIRT_GRASS {
                    grass_changes.push((idx, cur, TERRAIN_DIRT_GRASS));
                }
            }
        }
    }

    let count = changed_tiles.len() as i32;
    // Native `cWaterTool` (`0x497dd5..0x497dfe`) and `cWaterUndoable::Undo`
    // (`0x497aab..0x497ac4`): painting pond water charges `$15/tile`, while
    // Ctrl-removing pond water issues no refund (`$0`).
    let net_cost = match mode {
        WaterMode::Paint => count.saturating_mul(prices.water.max(0)),
        WaterMode::Remove => 0,
    };
    let affordable = net_cost <= 0 || net_cost <= available_funds(world);
    Some(WaterPlan {
        mode,
        drag: rect,
        water_changes,
        height_changes,
        grass_changes,
        created_water_array,
        net_cost,
        valid: true,
        affordable,
    })
}
