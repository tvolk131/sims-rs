//! Planning a wall or fence drag, room-box or demolition.

use super::*;

/// Plans a wall build or demolition operation without mutating `world`.
pub fn plan_wall_drag(
    world: &World,
    start_corner: [i32; 2],
    end_corner: [i32; 2],
    level: u8,
    style: WallStyle,
    mode: WallDragMode,
    prices: &BuildPrices,
) -> WallPlan {
    plan_wall_drag_with_catalog(
        world,
        None,
        start_corner,
        end_corner,
        level,
        style,
        mode,
        prices,
    )
}

/// Plans a wall build or demolition operation using `catalog` (when available)
/// to resolve exact `OBJD.object_type` values (`type == 8` portals vs
/// `type == 9` cursors/controllers).
#[allow(clippy::too_many_arguments)]
pub fn plan_wall_drag_with_catalog(
    world: &World,
    catalog: Option<&Catalog>,
    start_corner: [i32; 2],
    end_corner: [i32; 2],
    level: u8,
    style: WallStyle,
    mode: WallDragMode,
    prices: &BuildPrices,
) -> WallPlan {
    let active = usize::try_from(world.size).unwrap_or(0);
    let empty = WallPlan {
        level,
        wall_changes: Vec::new(),
        floor_changes: Vec::new(),
        net_cost: 0,
        valid: false,
        affordable: true,
        removed_objects: Vec::new(),
    };
    if !(1..=2).contains(&level) {
        return empty;
    }
    let level_idx = usize::from(level - 1);
    let Some(orig_walls) = world.arrays.get(&WALLS[level_idx]) else {
        return empty;
    };
    let Some(orig_floors) = world.arrays.get(&FLOORS[level_idx]) else {
        return empty;
    };
    if orig_walls.stride != WALL_CELL || orig_floors.stride != 2 {
        return empty;
    }

    let segments = match mode {
        WallDragMode::Build | WallDragMode::Demolish => {
            wall_line_segments(start_corner, end_corner, active)
        }
        WallDragMode::RoomBox | WallDragMode::RoomBoxDemolish => {
            wall_room_box_segments(start_corner, end_corner, active)
        }
    };
    if segments.is_empty() {
        return empty;
    }

    let mut walls_buf = orig_walls.data.clone();
    let mut floors_buf = orig_floors.data.clone();
    let mut net_cost = 0i32;
    let mut removed_set = BTreeSet::new();
    let mut any_change = false;
    let new_style = style.style_id();
    let new_pattern = style.default_pattern();
    let seg_price = prices.style_price(new_style);

    let mut demolished_tiles = BTreeSet::new();

    for seg in segments {
        let x = usize::from(seg.tile[0]);
        let y = usize::from(seg.tile[1]);
        if !is_buildable_tile(world, x, y, level) {
            return WallPlan {
                valid: false,
                ..empty
            };
        }
        if !mode.is_demolish() && !tile_supports_wall_segment(world, seg, level, new_style) {
            return WallPlan {
                valid: false,
                ..empty
            };
        }
        let mut cell = ExpandedWall::get(&walls_buf, active, x, y);
        let is_diag = seg.bit == WALL_DESCENDING || seg.bit == WALL_ASCENDING;

        if mode.is_demolish() {
            if (cell.segments & seg.bit) == 0 {
                continue;
            }
            if !is_diag {
                let neighbor_locked = match seg.bit {
                    WALL_WEST => x > 0 && is_locked_tile(world, x - 1, y),
                    WALL_NORTH => y > 0 && is_locked_tile(world, x, y - 1),
                    _ => false,
                };
                if neighbor_locked
                    || cardinal_wall_demolish_blocked_by_objects(world, catalog, seg, level)
                {
                    return WallPlan {
                        valid: false,
                        ..empty
                    };
                }
            }
            // Refund wall segment + any applied wallpapers on its faces.
            let old_style = match seg.bit {
                WALL_WEST => cell.styles[0].unwrap_or(1),
                WALL_NORTH => cell.styles[1].unwrap_or(1),
                WALL_DESCENDING => cell.styles[4].unwrap_or(1),
                WALL_ASCENDING => cell.styles[5].unwrap_or(1),
                _ => 1,
            };
            net_cost -= build_refund(prices.style_price(old_style));
            let mut preserve_neighbor_bytes: Option<(usize, [u8; 2])> = None;
            match seg.bit {
                WALL_WEST => {
                    net_cost -= build_refund(prices.wall_price(cell.patterns[0]));
                    if x > 0 {
                        let west_cell = ExpandedWall::get(&walls_buf, active, x - 1, y);
                        if (west_cell.segments & (WALL_DESCENDING | WALL_ASCENDING)) != 0 {
                            // Neighbor holds a diagonal whose side-1 pattern shares
                            // bytes `+12..+14`; preserve it across `cell.put`.
                            let off = cell_index(x - 1, y) * WALL_CELL + 12;
                            preserve_neighbor_bytes =
                                Some((off, [walls_buf[off], walls_buf[off + 1]]));
                        } else {
                            net_cost -= build_refund(prices.wall_price(west_cell.patterns[2]));
                        }
                    }
                    cell.patterns[0] = 0;
                    cell.styles[0] = Some(1);
                }
                WALL_NORTH => {
                    net_cost -= build_refund(prices.wall_price(cell.patterns[1]));
                    if y > 0 {
                        let north_cell = ExpandedWall::get(&walls_buf, active, x, y - 1);
                        if (north_cell.segments & (WALL_DESCENDING | WALL_ASCENDING)) != 0 {
                            // Neighbor holds a diagonal whose side-0 pattern shares
                            // bytes `+10..+12`; preserve it across `cell.put`.
                            let off = cell_index(x, y - 1) * WALL_CELL + 10;
                            preserve_neighbor_bytes =
                                Some((off, [walls_buf[off], walls_buf[off + 1]]));
                        } else {
                            net_cost -= build_refund(prices.wall_price(north_cell.patterns[3]));
                        }
                    }
                    cell.patterns[1] = 0;
                    cell.styles[1] = Some(1);
                }
                WALL_DESCENDING => {
                    net_cost -= build_refund(prices.wall_price(cell.patterns[4]));
                    net_cost -= build_refund(prices.wall_price(cell.patterns[5]));
                    cell.patterns[4] = 0;
                    cell.patterns[5] = 0;
                    if read_floor(&floors_buf, x, y) == SPLIT_FLOOR_ID {
                        // Restore split diagonal tile floor to the surviving half's floor.
                        let f0 = cell.styles[0].unwrap_or(0);
                        let f1 = cell.patterns[0];
                        write_floor(&mut floors_buf, x, y, if f0 != 0 { f0 } else { f1 });
                        cell.styles[0] = Some(1);
                        cell.patterns[0] = 0;
                    }
                }
                WALL_ASCENDING => {
                    net_cost -= build_refund(prices.wall_price(cell.patterns[6]));
                    net_cost -= build_refund(prices.wall_price(cell.patterns[7]));
                    cell.patterns[6] = 0;
                    cell.patterns[7] = 0;
                    if read_floor(&floors_buf, x, y) == SPLIT_FLOOR_ID {
                        let f0 = cell.styles[0].unwrap_or(0);
                        let f1 = cell.patterns[0];
                        write_floor(&mut floors_buf, x, y, if f0 != 0 { f0 } else { f1 });
                        cell.styles[0] = Some(1);
                        cell.patterns[0] = 0;
                    }
                }
                _ => {}
            }
            cell.segments &= !seg.bit;
            if cell.put(&mut walls_buf, active, x, y).is_none() {
                return WallPlan {
                    valid: false,
                    ..empty
                };
            }
            if let Some((off, saved)) = preserve_neighbor_bytes {
                walls_buf[off..off + 2].copy_from_slice(&saved);
            }
            demolished_tiles.insert([x as u8, y as u8]);
            if seg.bit == WALL_WEST && x > 0 {
                demolished_tiles.insert([(x - 1) as u8, y as u8]);
            } else if seg.bit == WALL_NORTH && y > 0 {
                demolished_tiles.insert([x as u8, (y - 1) as u8]);
            }
            any_change = true;
        } else {
            // Building a wall segment.
            if (cell.segments & seg.bit) != 0 {
                continue;
            }
            // Crossing diagonal walls on the same tile are forbidden (`World::rebuild_rooms`
            // rejects `0x30`, matching native `0x49539a`).
            if is_diag {
                if (cell.segments & (WALL_DESCENDING | WALL_ASCENDING)) != 0
                    || (cell.segments & 0x0f) != 0
                    || tile_has_blocking_object(world, catalog, seg.tile, level)
                {
                    return WallPlan {
                        valid: false,
                        ..empty
                    };
                }
                // Preserve any existing floor in both split halves if the tile was floored.
                let cur_floor = read_floor(&floors_buf, x, y);
                if cur_floor != 0 && cur_floor != SPLIT_FLOOR_ID {
                    write_floor(&mut floors_buf, x, y, SPLIT_FLOOR_ID);
                    cell.styles[0] = Some(cur_floor);
                    cell.patterns[0] = cur_floor;
                }
            } else if (cell.segments & (WALL_DESCENDING | WALL_ASCENDING)) != 0
                || cardinal_wall_blocked_by_objects(world, seg, level)
            {
                return WallPlan {
                    valid: false,
                    ..empty
                };
            }
            cell.segments |= seg.bit;
            match seg.bit {
                WALL_WEST => {
                    cell.styles[0] = Some(new_style);
                    cell.patterns[0] = new_pattern;
                    cell.flags |= 0x03;
                }
                WALL_NORTH => {
                    cell.styles[1] = Some(new_style);
                    cell.patterns[1] = new_pattern;
                    cell.flags |= 0x0c;
                }
                WALL_DESCENDING => {
                    cell.styles[4] = Some(new_style);
                    cell.patterns[4] = new_pattern;
                    cell.patterns[5] = new_pattern;
                    if read_floor(&floors_buf, x, y) != SPLIT_FLOOR_ID {
                        cell.styles[0] = Some(1);
                        cell.patterns[0] = 0;
                    }
                }
                WALL_ASCENDING => {
                    cell.styles[5] = Some(new_style);
                    cell.patterns[6] = new_pattern;
                    cell.patterns[7] = new_pattern;
                    if read_floor(&floors_buf, x, y) != SPLIT_FLOOR_ID {
                        cell.styles[0] = Some(1);
                        cell.patterns[0] = 0;
                    }
                }
                _ => {}
            }
            if cell.put(&mut walls_buf, active, x, y).is_none() {
                return WallPlan {
                    valid: false,
                    ..empty
                };
            }
            // Mirror default fence pattern onto neighbor's facing side (`0x494390`..`0x494600`),
            // skipping diagonal neighbors whose `+10`/`+12` bytes store diagonal wallpaper.
            if new_pattern != 0 {
                if seg.bit == WALL_WEST && x > 0 {
                    let mut west = ExpandedWall::get(&walls_buf, active, x - 1, y);
                    if (west.segments & (WALL_DESCENDING | WALL_ASCENDING)) == 0 {
                        west.patterns[2] = new_pattern;
                        let _ = west.put(&mut walls_buf, active, x - 1, y);
                    }
                } else if seg.bit == WALL_NORTH && y > 0 {
                    let mut north = ExpandedWall::get(&walls_buf, active, x, y - 1);
                    if (north.segments & (WALL_DESCENDING | WALL_ASCENDING)) == 0 {
                        north.patterns[3] = new_pattern;
                        let _ = north.put(&mut walls_buf, active, x, y - 1);
                    }
                }
            }
            net_cost += seg_price;
            any_change = true;
        }
    }

    for tile in demolished_tiles {
        for id in detached_wall_objects_on_tile(
            world,
            catalog,
            &orig_walls.data,
            &walls_buf,
            active,
            tile,
            level,
        ) {
            removed_set.insert(id);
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
    let mut floor_changes = Vec::new();
    for idx in 0..(FULL_SIZE * FULL_SIZE) {
        let off = idx * 2;
        let b = u16::from_le_bytes([orig_floors.data[off], orig_floors.data[off + 1]]);
        let a = u16::from_le_bytes([floors_buf[off], floors_buf[off + 1]]);
        if b != a {
            floor_changes.push((idx, b, a));
        }
    }

    let affordable = net_cost <= 0 || net_cost <= available_funds(world);
    WallPlan {
        level,
        wall_changes,
        floor_changes,
        net_cost,
        valid: any_change,
        affordable,
        removed_objects: removed_set.into_iter().collect(),
    }
}
