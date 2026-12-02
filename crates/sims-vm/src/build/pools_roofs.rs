//! Planning pool digs and demolition, and roof pattern and pitch.

use super::*;

pub(super) fn tile_flat_elevation(world: &World, x: usize, y: usize) -> Option<u8> {
    let heights = world.arrays.get(&HEIGHTS_ARRAY)?;
    if heights.stride != 4 {
        return None;
    }
    let off = cell_index(x, y) * 4;
    let c = heights.data.get(off..off + 4)?;
    (c[0] == c[1] && c[1] == c[2] && c[2] == c[3]).then_some(c[0])
}

pub(super) fn tile_supports_pool_dig(world: &World, x: usize, y: usize) -> bool {
    is_buildable_tile(world, x, y, 1)
        && !is_locked_tile(world, x, y)
        && is_flat_tile(world, x, y)
        && !is_water_tile(world, x, y)
        && !tile_has_any_wall(world, x, y, 0)
        && !tile_has_any_wall(world, x, y, 1)
        && !tile_has_any_floor(world, x, y, 0)
        && !tile_has_any_floor(world, x, y, 1)
        && !tile_has_non_cursor_object(world, x, y, Some(1))
}

/// Native `cPoolTool::CanDemolish` (`0x49000b..0x490085`): walks the
/// registered person vector (`world.people`, `[world + 0x14] + 0x84`) and
/// refuses demolishing any tile of a pool room while any registered person has
/// `data[29] == room_id` (error `0x2c`).
fn pool_room_has_swimmer(world: &World, x: usize, y: usize) -> bool {
    let idx = cell_index(x, y);
    let room_id = world.rooms.map[0].get(idx).copied().unwrap_or(-1);
    if room_id < 0
        || !world
            .rooms
            .rooms
            .get(&room_id)
            .is_some_and(|room| room.pool)
    {
        return false;
    }
    world.people.iter().any(|pid| {
        world
            .objects
            .get(pid)
            .is_some_and(|obj| obj.data.get(29).copied().unwrap_or(-1) == room_id)
    })
}

pub(super) fn tile_supports_pool_demolish(world: &World, x: usize, y: usize) -> bool {
    is_buildable_tile(world, x, y, 1)
        && !is_locked_tile(world, x, y)
        && !pool_room_has_swimmer(world, x, y)
        && !tile_has_non_cursor_object(world, x, y, Some(1))
}

/// Plans swimming pool drag digging or Ctrl demolition (`Arry 9`, flat-ground
/// & no-wall/no-floor/no-object guards, exact `$75` pricing and 80% `$60` refund).
pub fn plan_pool_edit(
    world: &World,
    start_tile: [i32; 2],
    end_tile: [i32; 2],
    mode: PoolMode,
    prices: &ToolPrices,
) -> PoolPlan {
    let active = usize::try_from(world.size).unwrap_or(0);
    let empty = PoolPlan {
        mode,
        pool_changes: Vec::new(),
        created_pool_array: false,
        net_cost: 0,
        valid: false,
        affordable: true,
    };
    if active < 4 {
        return empty;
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
        return empty;
    }

    let created_pool_array = !world.arrays.contains_key(&POOL_ARRAY);
    let orig_pool: Vec<u8> = match world.arrays.get(&POOL_ARRAY) {
        Some(a) if a.stride == 1 && a.data.len() == FULL_SIZE * FULL_SIZE => a.data.clone(),
        Some(_) => return empty,
        None => vec![0xff; FULL_SIZE * FULL_SIZE],
    };
    let mut pool_buf = orig_pool.clone();
    let mut changed_tiles = Vec::new();
    let mut pool_elev: Option<u8> = None;

    for x in min_x..=max_x {
        for y in min_y..=max_y {
            let ux = x as usize;
            let uy = y as usize;
            let idx = cell_index(ux, uy);
            let is_pool = orig_pool[idx] < 16;
            match mode {
                PoolMode::Dig => {
                    let Some(elev) = tile_flat_elevation(world, ux, uy) else {
                        return empty;
                    };
                    if let Some(expected) = pool_elev {
                        if elev != expected {
                            return empty;
                        }
                    } else {
                        pool_elev = Some(elev);
                    }
                    if is_pool {
                        continue;
                    }
                    if !tile_supports_pool_dig(world, ux, uy) {
                        return empty;
                    }
                    // Adjacent existing pool tiles must share the same flat elevation.
                    for (nx, ny) in [
                        (ux.checked_sub(1), Some(uy)),
                        ((ux + 1 < active).then_some(ux + 1), Some(uy)),
                        (Some(ux), uy.checked_sub(1)),
                        (Some(ux), (uy + 1 < active).then_some(uy + 1)),
                    ] {
                        let (Some(nx), Some(ny)) = (nx, ny) else {
                            continue;
                        };
                        if orig_pool[cell_index(nx, ny)] < 16
                            && tile_flat_elevation(world, nx, ny) != Some(elev)
                        {
                            return empty;
                        }
                    }
                    pool_buf[idx] = 0;
                    changed_tiles.push((ux, uy));
                }
                PoolMode::Demolish => {
                    if !is_pool {
                        continue;
                    }
                    if !tile_supports_pool_demolish(world, ux, uy) {
                        return empty;
                    }
                    pool_buf[idx] = 0xff;
                    changed_tiles.push((ux, uy));
                }
            }
        }
    }

    if changed_tiles.is_empty() {
        return empty;
    }

    recompute_water_pool_masks_around(&mut pool_buf, active, &changed_tiles);

    let mut pool_changes = Vec::new();
    for idx in 0..(FULL_SIZE * FULL_SIZE) {
        if orig_pool[idx] != pool_buf[idx] {
            pool_changes.push((idx, orig_pool[idx], pool_buf[idx]));
        }
    }

    let changed_count = changed_tiles.len() as i32;

    let net_cost = match mode {
        PoolMode::Dig => changed_count.saturating_mul(prices.pool.max(0)),
        PoolMode::Demolish => -changed_count.saturating_mul(build_refund(prices.pool)),
    };
    let affordable = net_cost <= 0 || net_cost <= available_funds(world);
    PoolPlan {
        mode,
        pool_changes,
        created_pool_array,
        net_cost,
        valid: true,
        affordable,
    }
}

/// Reads the lot's active [`RoofState`] from `world`, falling back to `base`
/// (parsed from the house file's `HOUS 0` via [`RoofState::from_house_view`])
/// when no Build Mode roof edit has overridden it yet.
pub fn roof_state_with_base(world: &World, base: &RoofState) -> RoofState {
    world
        .arrays
        .get(&ROOF_META_ARRAY)
        .and_then(|arr| RoofState::decode(&arr.data))
        .unwrap_or_else(|| base.clone())
}

/// Reads the lot's active [`RoofState`] from `world`, falling back to
/// [`RoofState::default`] (`r1_`, `Medium`) when never edited.
pub fn roof_state(world: &World) -> RoofState {
    roof_state_with_base(world, &RoofState::default())
}

/// Plans changing the lot's roof texture pattern and/or pitch (`$0`), using
/// `base` (parsed from the house file's `HOUS 0`) as the untouched fallback so
/// partial edits preserve the untouched field and selecting `"r1_"` on a
/// non-default house is not treated as a no-op.
pub fn plan_roof_edit_with_base(
    world: &World,
    base: &RoofState,
    pattern: Option<&str>,
    pitch: Option<RoofPitch>,
) -> RoofPlan {
    let before_raw = world
        .arrays
        .get(&ROOF_META_ARRAY)
        .map(|arr| arr.data.clone());
    let before = roof_state_with_base(world, base);
    let next_pattern = match pattern {
        Some(raw) => {
            let norm = normalize_roof_stem(raw);
            if norm.is_empty() {
                return RoofPlan {
                    before_raw,
                    after: before.clone(),
                    before,
                    valid: false,
                };
            }
            norm
        }
        None => before.pattern.clone(),
    };
    let next_pitch = pitch.unwrap_or(before.pitch);
    let after = RoofState {
        pattern: next_pattern,
        pitch: next_pitch,
    };
    let valid = after != before;
    RoofPlan {
        before_raw,
        before,
        after,
        valid,
    }
}

/// Plans changing the lot's roof texture pattern and/or pitch (`$0`) against
/// [`RoofState::default`]. Prefer [`plan_roof_edit_with_base`] when a house's
/// `HOUS 0` roof baseline is known.
pub fn plan_roof_edit(world: &World, pattern: Option<&str>, pitch: Option<RoofPitch>) -> RoofPlan {
    plan_roof_edit_with_base(world, &RoofState::default(), pattern, pitch)
}

/// Plans switching the lot's roof pattern stem against a house `HOUS 0` baseline.
pub fn plan_roof_pattern_with_base(world: &World, base: &RoofState, pattern: &str) -> RoofPlan {
    plan_roof_edit_with_base(world, base, Some(pattern), None)
}

/// Plans switching the lot's roof pitch preset against a house `HOUS 0` baseline.
pub fn plan_roof_pitch_with_base(world: &World, base: &RoofState, pitch: RoofPitch) -> RoofPlan {
    plan_roof_edit_with_base(world, base, None, Some(pitch))
}

/// Plans switching the lot's roof pattern stem (e.g. `"r2_"` or `"r2_.bmp"`).
pub fn plan_roof_pattern(world: &World, pattern: &str) -> RoofPlan {
    plan_roof_edit(world, Some(pattern), None)
}

/// Plans switching the lot's roof pitch preset.
pub fn plan_roof_pitch(world: &World, pitch: RoofPitch) -> RoofPlan {
    plan_roof_edit(world, None, Some(pitch))
}
