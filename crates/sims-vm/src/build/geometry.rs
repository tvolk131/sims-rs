//! Wall corner snapping, cursor positions and wall drag segments.

use super::*;

/// Snaps fine lot coordinates `[x, y]` to the nearest tile grid corner
/// (`0x48b717`: add 16 if `(coord & 15) >= 8`, then `>> 4`).
pub fn snap_wall_corner(fine: [i32; 2], active: usize) -> [i32; 2] {
    let snap = |v: i32| -> i32 {
        let rounded = if v.rem_euclid(16) >= 8 { v + 16 } else { v };
        (rounded >> 4).clamp(1, (active as i32 - 1).max(1))
    };
    [snap(fine[0]), snap(fine[1])]
}

/// The wall corner grid's size in each direction: 64 tiles have 65
/// corners, 0 to 64, which is why a corner turns through `64 - c` and a
/// tile through `63 - t` (`0x434f58`).
const CORNER_SPAN: i32 = 64;

/// The fine reflection a lot point is turned through to and from the view
/// by the port's renderer (`sims-render`'s `Camera::rotate_fine` and
/// `unproject_fine`, `1024 - v`). 1.91 never turns a fine point back to the
/// lot for the Wall tool: it rounds the view point and turns the corner.
const VIEW_FINE_SPAN: i32 = CORNER_SPAN * 16;

/// Snaps fine *view* coordinates `[x, y]` at `rotation` (0 to 3, the
/// scene's `+0x84`) to the nearest wall corner, and gives that corner in
/// the lot, clamped to `1..=active - 1` as [`snap_wall_corner`] does.
///
/// This is the press's rounding as 1.91 does it (`0x48af6f` → `0x48b717`
/// at `0x48aff6`): the point is still in the view, `y` is rounded and then
/// `x`, each up by a tile when its fraction (`v * 0.0625 - (v >> 4)`,
/// `0x667278` and `0x666578`) is at least one half, then `0x485f6d` keeps
/// the tile's centre and the press takes `>> 4`. That corner is in the
/// view, and the Wall tool turns it to the lot as a corner: at rotation 1
/// the view corner `(x, y)` is the lot corner `(y, 64 - x)`, at 2 it is
/// `(64 - x, 64 - y)` and at 3 `(64 - y, x)`.
///
/// Rounding the view point and rounding the lot point differ only on a
/// half-tile tie (`v % 16 == 8`) on an axis the turn reflects, where the
/// lot point's fraction is `16 - 8`: the view rounds that tie up, which is
/// down in the lot. [`snap_wall_corner`] rounds the lot point, so it is
/// this function only at rotation 0.
pub fn snap_wall_corner_in_view(view_fine: [i32; 2], active: usize, rotation: u8) -> [i32; 2] {
    // Saturating, so a point far off the lot still clamps to its own
    // edge rather than wrapping to the other one.
    let round = |v: i32| -> i32 {
        (if v.rem_euclid(16) >= 8 {
            v.saturating_add(16)
        } else {
            v
        }) >> 4
    };
    let [x, y] = [round(view_fine[0]), round(view_fine[1])];
    let m = CORNER_SPAN;
    let corner = match rotation & 3 {
        1 => [y, m - x],
        2 => [m - x, m - y],
        3 => [m - y, x],
        _ => [x, y],
    };
    let high = (active as i32 - 1).max(1);
    corner.map(|c| c.clamp(1, high))
}

/// Snaps a fine *lot* point to the nearest wall corner as 1.91's press
/// does in the view at `rotation` ([`snap_wall_corner_in_view`]). `fine`
/// is a lot point the port's renderer turned from the view through
/// `1024 - v` (`sims-render`'s `unproject_fine` and `unproject_terrain`),
/// which this turns back exactly before rounding, so the tie-breaking is
/// the view's. At rotation 0 this is [`snap_wall_corner`].
pub fn snap_wall_corner_turned(fine: [i32; 2], active: usize, rotation: u8) -> [i32; 2] {
    let m = VIEW_FINE_SPAN;
    let [x, y] = fine;
    let flip = |v: i32| m.saturating_sub(v);
    let view = match rotation & 3 {
        1 => [flip(y), x],
        2 => [flip(x), flip(y)],
        3 => [y, flip(x)],
        _ => [x, y],
    };
    snap_wall_corner_in_view(view, active, rotation)
}

/// Native `"Wall Cursor"` fine position for the Wall Tool (`0x48b7cd`):
/// `(corner_x * 16 + 1, corner_y * 16 + 1, level)`.
pub fn wall_cursor_fine(corner: [i32; 2], level: u8) -> [i32; 3] {
    [corner[0] * 16 + 1, corner[1] * 16 + 1, i32::from(level)]
}

/// Native `"Wall Cursor"` fine position for the Wallpaper Tool (`0x48a80e`):
/// `(tile_x * 16 + 8, tile_y * 16 + 8, level)` (or `+15` for descending diagonal).
pub fn wallpaper_cursor_fine(face: WallFace, level: u8) -> [i32; 3] {
    let base_x = i32::from(face.tile[0]) * 16;
    let base_y = i32::from(face.tile[1]) * 16;
    if face.bit == WALL_DESCENDING {
        [base_x + 15, base_y + 15, i32::from(level)]
    } else {
        [base_x + 8, base_y + 8, i32::from(level)]
    }
}

/// Native `"Wall Cursor"` facing `data[1]` for a wallpaper face (`0x48a813`..
/// `0x48a8a7`): `WEST -> edi 3`, `NORTH -> edi 0`, `EAST -> edi 1`,
/// `SOUTH -> edi 2`, rotated by `(-view_rotation) & 3`.
pub fn wallpaper_cursor_facing(face: WallFace, view_rotation: u8) -> Option<i16> {
    let base = match face.bit {
        WALL_WEST => 3i32,
        WALL_NORTH => 0,
        WALL_EAST => 1,
        WALL_SOUTH => 2,
        _ => return None,
    };
    let rot = (4 - i32::from(view_rotation & 3)) & 3;
    Some((((rot + base) * 2 + 8) % 8) as i16)
}

/// Computes the snapped 8-way wall segments between two grid corners
/// (`0x49474a`..`0x494c5e`).
pub fn wall_line_segments(start: [i32; 2], end: [i32; 2], active: usize) -> Vec<WallSegment> {
    let dx = end[0] - start[0];
    let dy = end[1] - start[1];
    if dx == 0 && dy == 0 {
        return Vec::new();
    }
    let adx = dx.abs();
    let ady = dy.abs();
    let diag_asc = (dx - dy).abs() / 2;
    let diag_desc = (dx + dy).abs() / 2;

    let (sx, sy, steps) = if adx < ady && adx <= diag_asc && adx <= diag_desc {
        (0, if dy >= 0 { 1 } else { -1 }, ady)
    } else if ady < adx && ady <= diag_asc && ady <= diag_desc {
        (if dx >= 0 { 1 } else { -1 }, 0, adx)
    } else if diag_asc < adx && diag_asc < ady && diag_asc < diag_desc {
        let s = if dx + dy >= 0 { 1 } else { -1 };
        (s, s, (dx + dy).abs() / 2)
    } else {
        let s = if dx - dy >= 0 { 1 } else { -1 };
        (s, -s, (dx - dy).abs() / 2)
    };

    let mut out = Vec::with_capacity(steps.max(0) as usize);
    let mut cx = start[0];
    let mut cy = start[1];
    for _ in 0..steps {
        if let Some(seg) = step_to_segment(cx, cy, sx, sy, active) {
            out.push(seg);
        }
        cx += sx;
        cy += sy;
    }
    out
}

/// Computes the four-sided rectangular room-box segments between opposite
/// corners `start` and `end` (Shift-drag, `0x49642c`).
pub fn wall_room_box_segments(start: [i32; 2], end: [i32; 2], active: usize) -> Vec<WallSegment> {
    let min_x = start[0].min(end[0]);
    let max_x = start[0].max(end[0]);
    let min_y = start[1].min(end[1]);
    let max_y = start[1].max(end[1]);
    if min_x == max_x && min_y == max_y {
        return Vec::new();
    }
    if min_x == max_x || min_y == max_y {
        return wall_line_segments(start, end, active);
    }
    let mut segs = Vec::new();
    // North edge (y = min_y) and South edge (y = max_y)
    for x in min_x..max_x {
        if let Some(s) = step_to_segment(x, min_y, 1, 0, active) {
            segs.push(s);
        }
        if let Some(s) = step_to_segment(x, max_y, 1, 0, active) {
            segs.push(s);
        }
    }
    // West edge (x = min_x) and East edge (x = max_x)
    for y in min_y..max_y {
        if let Some(s) = step_to_segment(min_x, y, 0, 1, active) {
            segs.push(s);
        }
        if let Some(s) = step_to_segment(max_x, y, 0, 1, active) {
            segs.push(s);
        }
    }
    segs
}

fn step_to_segment(cx: i32, cy: i32, sx: i32, sy: i32, active: usize) -> Option<WallSegment> {
    let (tx, ty, bit) = match (sx, sy) {
        (0, 1) => (cx, cy, WALL_WEST),
        (0, -1) => (cx, cy - 1, WALL_WEST),
        (1, 0) => (cx, cy, WALL_NORTH),
        (-1, 0) => (cx - 1, cy, WALL_NORTH),
        (1, 1) => (cx, cy, WALL_ASCENDING),
        (-1, -1) => (cx - 1, cy - 1, WALL_ASCENDING),
        (1, -1) => (cx, cy - 1, WALL_DESCENDING),
        (-1, 1) => (cx - 1, cy, WALL_DESCENDING),
        _ => return None,
    };
    if tx < 1 || ty < 1 || tx + 1 >= active as i32 || ty + 1 >= active as i32 {
        return None;
    }
    Some(WallSegment {
        tile: [tx as u8, ty as u8],
        bit,
    })
}

pub(super) fn cell_index(x: usize, y: usize) -> usize {
    x * FULL_SIZE + y
}

pub(super) fn read_floor(floors: &[u8], x: usize, y: usize) -> u16 {
    let at = cell_index(x, y) * 2;
    u16::from_le_bytes([floors[at], floors[at + 1]])
}

pub(super) fn write_floor(floors: &mut [u8], x: usize, y: usize, id: u16) {
    let at = cell_index(x, y) * 2;
    floors[at..at + 2].copy_from_slice(&id.to_le_bytes());
}
