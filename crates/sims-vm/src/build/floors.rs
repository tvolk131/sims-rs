//! Planning floor placement, fills and removal.

use super::*;

/// Plans a floor placement, drag rectangle, Shift room-fill, or Ctrl removal
/// without mutating `world`.
#[allow(clippy::too_many_arguments)]
pub fn plan_floor_edit(
    world: &World,
    start_tile: [i32; 2],
    end_tile: [i32; 2],
    level: u8,
    floor_id: u16,
    mode: FloorDragMode,
    prices: &BuildPrices,
    split_half: Option<u8>,
) -> FloorPlan {
    plan_floor(
        world,
        [start_tile, end_tile],
        level,
        floor_id,
        mode,
        prices,
        split_half,
        false,
    )
}

/// [`plan_floor_edit`] with the placement bypass `bypass` (`move_objects`,
/// `0x6e4ad4`): every lock the Floor tool tests passes under it (the hover's
/// `0x4886ed` and the tile worker's `0x488d4e` call `0x4887a4`, and
/// `0x48918d` gates `CanLayFloor`'s own at `0x4891a1..0x4891ad`); the pool,
/// flatness, support and object-flag checks still run.
#[allow(clippy::too_many_arguments)]
pub(super) fn plan_floor(
    world: &World,
    [start_tile, end_tile]: [[i32; 2]; 2],
    level: u8,
    floor_id: u16,
    mode: FloorDragMode,
    prices: &BuildPrices,
    split_half: Option<u8>,
    bypass: bool,
) -> FloorPlan {
    let active = usize::try_from(world.size).unwrap_or(0);
    let empty = FloorPlan {
        level,
        floor_changes: Vec::new(),
        wall_changes: Vec::new(),
        net_cost: 0,
        valid: false,
        affordable: true,
    };
    if !(1..=2).contains(&level) {
        return empty;
    }
    let level_idx = usize::from(level - 1);
    let Some(orig_floors) = world.arrays.get(&FLOORS[level_idx]) else {
        return empty;
    };
    let Some(orig_walls) = world.arrays.get(&WALLS[level_idx]) else {
        return empty;
    };
    if orig_floors.stride != 2 || orig_walls.stride != WALL_CELL {
        return empty;
    }

    let target_id = if mode.is_remove() { 0 } else { floor_id };
    let new_price = prices.floor_price(target_id);
    let mut floors_buf = orig_floors.data.clone();
    let mut walls_buf = orig_walls.data.clone();

    let mut targets: Vec<(usize, usize, Option<u8>)> = Vec::new();
    if mode.is_room_fill() {
        let sx = usize::try_from(end_tile[0]).ok();
        let sy = usize::try_from(end_tile[1]).ok();
        let (Some(sx), Some(sy)) = (sx, sy) else {
            return empty;
        };
        if !buildable_tile(world, sx, sy, level, bypass) {
            return empty;
        }
        let clicked_idx = cell_index(sx, sy);
        let clicked_segs = orig_walls.data[clicked_idx * WALL_CELL];
        let clicked_room = world
            .rooms
            .halves
            .get(&[level, sx as u8, sy as u8])
            .and_then(|halves| {
                let wanted = diagonal_side_to_triangle(clicked_segs, split_half.unwrap_or(0))?;
                halves.iter().find(|h| h.triangle == wanted).map(|h| h.room)
            })
            .unwrap_or_else(|| {
                world.rooms.map[level_idx]
                    .get(clicked_idx)
                    .copied()
                    .unwrap_or(-1)
            });
        if clicked_room < 0 {
            return empty;
        }
        // Do not Shift-fill the entire outdoors (room 0) unless removing — wait:
        // native `0x4893d8` refuses Shift room-fill on outdoor room 0!
        if world
            .rooms
            .rooms
            .get(&clicked_room)
            .is_some_and(|r| r.outdoors)
        {
            return empty;
        }
        if let Some(room) = world.rooms.rooms.get(&clicked_room) {
            for &[tx, ty, tl] in &room.tiles {
                if tl != level {
                    continue;
                }
                let x = usize::from(tx);
                let y = usize::from(ty);
                if !buildable_tile(world, x, y, level, bypass) {
                    continue;
                }
                let segs = orig_walls.data[cell_index(x, y) * WALL_CELL];
                if let Some(halves) = world.rooms.halves.get(&[level, tx, ty]) {
                    for h in halves {
                        if h.room == clicked_room
                            && let Some(side) = diagonal_triangle_to_side(segs, h.triangle)
                        {
                            targets.push((x, y, Some(side)));
                        }
                    }
                } else if (segs & (WALL_DESCENDING | WALL_ASCENDING)) != 0 {
                    // Freestanding diagonal whose both triangles share `clicked_room`
                    // has no split record in `rooms.halves`; fill both split halves
                    // so `SPLIT_FLOOR_ID` and `wall_changes` stay consistent.
                    targets.push((x, y, Some(0)));
                    targets.push((x, y, Some(1)));
                } else {
                    targets.push((x, y, None));
                }
            }
        }
    } else {
        let min_x = start_tile[0].min(end_tile[0]).max(1);
        let max_x = start_tile[0].max(end_tile[0]).min(active as i32 - 2);
        let min_y = start_tile[1].min(end_tile[1]).max(1);
        let max_y = start_tile[1].max(end_tile[1]).min(active as i32 - 2);
        if min_x > max_x || min_y > max_y {
            return empty;
        }
        let single = min_x == max_x && min_y == max_y;
        for x in min_x..=max_x {
            for y in min_y..=max_y {
                let ux = x as usize;
                let uy = y as usize;
                if !buildable_tile(world, ux, uy, level, bypass) {
                    continue;
                }
                let segs = walls_buf[cell_index(ux, uy) * WALL_CELL];
                if (segs & (WALL_DESCENDING | WALL_ASCENDING)) != 0 {
                    if single {
                        targets.push((ux, uy, Some(split_half.unwrap_or(0))));
                    } else {
                        targets.push((ux, uy, Some(0)));
                        targets.push((ux, uy, Some(1)));
                    }
                } else {
                    targets.push((ux, uy, None));
                }
            }
        }
    }

    let funds = available_funds(world);
    let mut net_cost = 0i32;
    let mut any_change = false;
    let mut affordable = true;

    for (x, y, half) in targets {
        let idx = cell_index(x, y);
        let cur_floor = read_floor(&floors_buf, x, y);
        let segs = walls_buf[idx * WALL_CELL];
        let is_diag = (segs & (WALL_DESCENDING | WALL_ASCENDING)) != 0;
        let is_split = is_diag && half.is_some();

        // Native `cNewFloorTool` (`0x488d18`) ALWAYS runs `CanLayFloor`
        // (`0x48913d`: unlocked, non-pool, flat, buildable, `data[42] & 0x0001`)
        // before branching into split-half (`0x488e2f`, which skips
        // `CanRemoveFloor`) vs whole-tile (`0x488f93`, where removal ALSO calls
        // `CanRemoveFloor` at `0x489007`: `data[42] & 0x0002`, plus `0x0200` on
        // level 2).
        if !tile_supports_build(world, x, y, level, bypass)
            || !tile_objects_allow_floor_lay(world, x, y, level)
        {
            continue;
        }
        if mode.is_remove() && !is_split && !tile_objects_allow_floor_remove(world, x, y, level) {
            continue;
        }

        if is_diag && let Some(h) = half {
            // Split diagonal tile (`floor == 255`, halves in `styles[0]` and `patterns[0]`).
            let off = idx * WALL_CELL;
            let mut h0 = if cur_floor == SPLIT_FLOOR_ID {
                u16::from_le_bytes([walls_buf[off + 2], walls_buf[off + 3]])
            } else {
                cur_floor
            };
            let mut h1 = if cur_floor == SPLIT_FLOOR_ID {
                u16::from_le_bytes([walls_buf[off + 6], walls_buf[off + 7]])
            } else {
                cur_floor
            };
            let old_half = if h == 0 { h0 } else { h1 };
            if old_half == target_id {
                continue;
            }
            // Native `cNewFloorTool` (`0x488e2f..0x488e4e`): split-half pricing
            // looks up `floor_price(new_floor_id) / 2` (so removing a split half
            // with `new_floor_id == 0` yields `$0`, unlike full-tile removal at
            // `0x488fb2` which refunds 80% of `old_floor`).
            let delta = if mode.is_remove() { 0 } else { new_price / 2 };
            if net_cost + delta > funds {
                affordable = false;
                if !mode.is_room_fill() {
                    break;
                }
                continue;
            }
            if h == 0 {
                h0 = target_id;
            } else {
                h1 = target_id;
            }
            if h0 == 0 && h1 == 0 {
                write_floor(&mut floors_buf, x, y, 0);
                walls_buf[off + 2..off + 4].copy_from_slice(&1u16.to_le_bytes());
                walls_buf[off + 6..off + 8].copy_from_slice(&0u16.to_le_bytes());
            } else {
                write_floor(&mut floors_buf, x, y, SPLIT_FLOOR_ID);
                walls_buf[off + 2..off + 4].copy_from_slice(&h0.to_le_bytes());
                walls_buf[off + 6..off + 8].copy_from_slice(&h1.to_le_bytes());
            }
            net_cost += delta;
            any_change = true;
        } else {
            if cur_floor == target_id {
                continue;
            }
            let delta = if mode.is_remove() {
                -build_refund(prices.floor_price(cur_floor))
            } else {
                new_price
            };
            if net_cost + delta > funds {
                affordable = false;
                if !mode.is_room_fill() {
                    break;
                }
                continue;
            }
            write_floor(&mut floors_buf, x, y, target_id);
            net_cost += delta;
            any_change = true;
        }
    }

    if mode.is_room_fill() && !affordable {
        // Native Shift room-fill refuses if the whole room cannot be afforded.
        return FloorPlan {
            affordable: false,
            ..empty
        };
    }

    let mut floor_changes = Vec::new();
    for idx in 0..(FULL_SIZE * FULL_SIZE) {
        let off = idx * 2;
        let b = u16::from_le_bytes([orig_floors.data[off], orig_floors.data[off + 1]]);
        let a = u16::from_le_bytes([floors_buf[off], floors_buf[off + 1]]);
        if b != a {
            floor_changes.push((idx, b, a));
        }
    }
    let mut wall_changes = Vec::new();
    for idx in 0..(FULL_SIZE * FULL_SIZE) {
        let off = idx * WALL_CELL;
        let before = &orig_walls.data[off..off + WALL_CELL];
        let after = &walls_buf[off..off + WALL_CELL];
        if before != after {
            let mut b = [0u8; WALL_CELL];
            let mut a = [0u8; WALL_CELL];
            b.copy_from_slice(before);
            a.copy_from_slice(after);
            wall_changes.push((idx, b, a));
        }
    }

    FloorPlan {
        level,
        floor_changes,
        wall_changes,
        net_cost,
        valid: any_change,
        affordable: affordable && (net_cost <= 0 || net_cost <= funds),
    }
}
