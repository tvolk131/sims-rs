//! Planning wallpaper on wall faces and whole rooms.

use super::*;

/// Reads the style ID of a wall segment on `cell` (`0x467dec`).
fn face_style(cell: &ExpandedWall, face: WallFace) -> u16 {
    match face.bit {
        WALL_WEST => cell.styles[0].unwrap_or(1),
        WALL_NORTH => cell.styles[1].unwrap_or(1),
        WALL_EAST => cell.styles[2].unwrap_or(1),
        WALL_SOUTH => cell.styles[3].unwrap_or(1),
        WALL_DESCENDING => cell.styles[4].unwrap_or(1),
        WALL_ASCENDING => cell.styles[5].unwrap_or(1),
        _ => 1,
    }
}

/// Maps `(face.bit, face.side)` to the index into `ExpandedWall::patterns`
/// (`0x43517c`).
fn face_pattern_index(face: WallFace) -> Option<usize> {
    match (face.bit, face.side) {
        (WALL_WEST, _) => Some(0),
        (WALL_NORTH, _) => Some(1),
        (WALL_EAST, _) => Some(2),
        (WALL_SOUTH, _) => Some(3),
        (WALL_DESCENDING, 0) => Some(4),
        (WALL_DESCENDING, _) => Some(5),
        (WALL_ASCENDING, 0) => Some(6),
        (WALL_ASCENDING, _) => Some(7),
        _ => None,
    }
}

/// Maps a `rooms.halves` triangle (`1` SW, `2` SE, `3` NE, `4` NW) to the
/// geometric diagonal side/half (`0` or `1`) used by [`WallFace::side`],
/// `split_half`, and `sims-render`.
pub(super) fn diagonal_triangle_to_side(segments: u8, triangle: u8) -> Option<u8> {
    if (segments & WALL_DESCENDING) != 0 {
        match triangle {
            4 => Some(0), // NW (`x + y < 16`)
            2 => Some(1), // SE (`x + y >= 16`)
            _ => None,
        }
    } else if (segments & WALL_ASCENDING) != 0 {
        match triangle {
            1 => Some(0), // SW (`x < y`)
            3 => Some(1), // NE (`x > y`)
            _ => None,
        }
    } else {
        None
    }
}

/// Maps a geometric diagonal side/half (`0` or `1`) to its `rooms.halves`
/// triangle (`1` SW, `2` SE, `3` NE, `4` NW).
pub(super) fn diagonal_side_to_triangle(segments: u8, side: u8) -> Option<u8> {
    if (segments & WALL_DESCENDING) != 0 {
        Some(if side == 0 { 4 } else { 2 })
    } else if (segments & WALL_ASCENDING) != 0 {
        Some(if side == 0 { 1 } else { 3 })
    } else {
        None
    }
}

/// Whether a split-tile `triangle` (`1` SW, `2` SE, `3` NE, `4` NW) touches a
/// cardinal wall edge (`WALL_WEST`, `WALL_NORTH`, `WALL_EAST`, `WALL_SOUTH`).
fn triangle_touches_cardinal(triangle: u8, bit: u8) -> bool {
    match bit {
        WALL_NORTH => matches!(triangle, 3 | 4),
        WALL_SOUTH => matches!(triangle, 1 | 2),
        WALL_WEST => matches!(triangle, 1 | 4),
        WALL_EAST => matches!(triangle, 2 | 3),
        _ => false,
    }
}

/// Resolves the room ID bordering `face` on `level`, using geometric triangle
/// direction on split diagonal tiles (`0x48ab9c..0x48ac42`) rather than
/// flood-discovery slot order in `rooms.halves`.
fn wallpaper_face_room_id(world: &World, walls_data: &[u8], face: WallFace, level: u8) -> i16 {
    let level_idx = usize::from(level - 1);
    let x = usize::from(face.tile[0]);
    let y = usize::from(face.tile[1]);
    let idx = cell_index(x, y);
    if let Some(halves) = world.rooms.halves.get(&[level, face.tile[0], face.tile[1]]) {
        let segs = walls_data[idx * WALL_CELL];
        if matches!(face.bit, WALL_DESCENDING | WALL_ASCENDING) {
            if let Some(wanted) = diagonal_side_to_triangle(segs, face.side)
                && let Some(h) = halves.iter().find(|h| h.triangle == wanted)
            {
                return h.room;
            }
        } else if let Some(h) = halves
            .iter()
            .find(|h| triangle_touches_cardinal(h.triangle, face.bit))
        {
            return h.room;
        }
    }
    world.rooms.map[level_idx].get(idx).copied().unwrap_or(-1)
}

/// Collects every wall face bordering `room_id` on `level` for Shift room-fill
/// wallpaper (`0x48a933`, `0x48ab9c..0x48ac42`).
pub fn room_wallpaper_faces(world: &World, room_id: i16, level: u8) -> Vec<WallFace> {
    room_faces(world, room_id, level, false)
}

/// [`room_wallpaper_faces`] with the placement bypass `bypass`, under which
/// a locked tile's faces are filled too (Shift fill's validator `0x4936d2`
/// calls `0x4887a4` at `0x49374d`).
pub(super) fn room_faces(world: &World, room_id: i16, level: u8, bypass: bool) -> Vec<WallFace> {
    if !(1..=2).contains(&level) {
        return Vec::new();
    }
    let active = usize::try_from(world.size).unwrap_or(0);
    let level_idx = usize::from(level - 1);
    let Some(walls) = world.arrays.get(&WALLS[level_idx]) else {
        return Vec::new();
    };
    if walls.stride != WALL_CELL {
        return Vec::new();
    }
    let Some(room) = world.rooms.rooms.get(&room_id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for &[tx, ty, tl] in &room.tiles {
        if tl != level {
            continue;
        }
        let x = usize::from(tx);
        let y = usize::from(ty);
        if !buildable_tile(world, x, y, level, bypass) {
            continue;
        }
        let cell = ExpandedWall::get(&walls.data, active, x, y);
        let halves = world.rooms.halves.get(&[level, tx, ty]);
        for bit in [WALL_WEST, WALL_NORTH, WALL_EAST, WALL_SOUTH] {
            if (cell.segments & bit) != 0 {
                if let Some(halves) = halves
                    && !halves
                        .iter()
                        .any(|h| h.room == room_id && triangle_touches_cardinal(h.triangle, bit))
                {
                    continue;
                }
                out.push(WallFace {
                    tile: [tx, ty],
                    bit,
                    side: 0,
                });
            }
        }
        if (cell.segments & (WALL_DESCENDING | WALL_ASCENDING)) != 0 {
            let bit = if (cell.segments & WALL_DESCENDING) != 0 {
                WALL_DESCENDING
            } else {
                WALL_ASCENDING
            };
            if let Some(halves) = halves {
                for h in halves {
                    if h.room == room_id
                        && let Some(side) = diagonal_triangle_to_side(cell.segments, h.triangle)
                    {
                        out.push(WallFace {
                            tile: [tx, ty],
                            bit,
                            side,
                        });
                    }
                }
            } else {
                // Freestanding diagonal whose both sides belong to `room_id`
                // has no split-half record in `rooms.halves`.
                out.push(WallFace {
                    tile: [tx, ty],
                    bit,
                    side: 0,
                });
                out.push(WallFace {
                    tile: [tx, ty],
                    bit,
                    side: 1,
                });
            }
        }
    }
    out
}

/// Plans applying or stripping wallpaper on `faces` (or Shift room-fill from
/// the room of `faces[0]`) without mutating `world`.
pub fn plan_wallpaper_edit(
    world: &World,
    faces: &[WallFace],
    level: u8,
    pattern_id: u16,
    mode: WallpaperDragMode,
    prices: &BuildPrices,
) -> WallpaperPlan {
    plan_wallpaper(world, faces, level, pattern_id, mode, prices, false)
}

/// [`plan_wallpaper_edit`] with the placement bypass `bypass`
/// (`move_objects`, `0x6e4ad4`): the face lock of the Wallpaper tool's
/// validator (`0x4936d2` → `0x4887a4` at `0x49374d`) passes under it; the
/// face, pattern and style checks still run (`0x49377c..0x4937fb`).
pub(super) fn plan_wallpaper(
    world: &World,
    faces: &[WallFace],
    level: u8,
    pattern_id: u16,
    mode: WallpaperDragMode,
    prices: &BuildPrices,
    bypass: bool,
) -> WallpaperPlan {
    let active = usize::try_from(world.size).unwrap_or(0);
    let empty = WallpaperPlan {
        level,
        wall_changes: Vec::new(),
        changed_faces: Vec::new(),
        net_cost: 0,
        valid: false,
        affordable: true,
    };
    if !(1..=2).contains(&level) {
        return empty;
    }
    let level_idx = usize::from(level - 1);
    let Some(orig_walls) = world.arrays.get(&WALLS[level_idx]) else {
        return empty;
    };
    if orig_walls.stride != WALL_CELL || faces.is_empty() {
        return empty;
    }

    let resolved: Vec<WallFace> = if mode.is_room_fill() {
        let room_id = wallpaper_face_room_id(world, &orig_walls.data, faces[0], level);
        if room_id < 0 {
            faces.to_vec()
        } else {
            // Native `cNewWallpaperTool::ShiftFill` (`0x48a933..0x48ad67`)
            // walks every tile of the clicked face's room—including outdoor
            // room `0`—so Shift-clicking an exterior wall paints/strips all
            // exterior house faces on `level` (skipping fences and locked tiles).
            room_faces(world, room_id, level, bypass)
        }
    } else {
        faces.to_vec()
    };

    let target_pattern = if mode.is_strip() { 0 } else { pattern_id };
    let apply_price = prices.wall_price(target_pattern);
    let funds = available_funds(world);
    let mut walls_buf = orig_walls.data.clone();
    let mut changed_faces = Vec::new();
    let mut net_cost = 0i32;
    let mut any_change = false;
    let mut affordable = true;

    for face in resolved {
        let x = usize::from(face.tile[0]);
        let y = usize::from(face.tile[1]);
        if !buildable_tile(world, x, y, level, bypass) {
            continue;
        }
        let Some(pidx) = face_pattern_index(face) else {
            continue;
        };
        let mut cell = ExpandedWall::get(&walls_buf, active, x, y);
        if (cell.segments & face.bit) == 0 {
            continue;
        }
        // Native `0x4937da`: refuse to wallpaper fences/balustrades (styles 2, 12, 13, 14).
        if WallStyle::is_fence_style(face_style(&cell, face)) {
            continue;
        }
        let old = cell.patterns[pidx];
        if old == target_pattern {
            continue;
        }
        let delta = if mode.is_strip() {
            -build_refund(prices.wall_price(old))
        } else {
            apply_price
        };
        if net_cost + delta > funds {
            affordable = false;
            if !mode.is_room_fill() {
                break;
            }
            continue;
        }
        cell.patterns[pidx] = target_pattern;
        if cell.put(&mut walls_buf, active, x, y).is_none() {
            continue;
        }
        changed_faces.push(face);
        net_cost += delta;
        any_change = true;
    }

    if mode.is_room_fill() && !affordable {
        return WallpaperPlan {
            affordable: false,
            ..empty
        };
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

    WallpaperPlan {
        level,
        wall_changes,
        changed_faces,
        net_cost,
        valid: any_change,
        affordable: affordable && (net_cost <= 0 || net_cost <= funds),
    }
}
