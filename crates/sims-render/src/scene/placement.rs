//! Where sprites and object parts land on screen, and fine terrain
//! projection.

use super::*;

/// A draw group sprite's world offset (`object`), made safe: x and y in
/// sixteenths of a tile, z in height units, finite and clamped to a lot's
/// width so nonsense in a file cannot overflow anything.
pub(super) fn sprite_offset(object: [f32; 3]) -> [f32; 3] {
    let limit = (camera::ARRAY_SIZE * 16) as f32;
    object.map(|v| {
        if v.is_finite() {
            v.clamp(-limit, limit)
        } else {
            0.0
        }
    })
}

/// How many screen pixels a sprite rises for its world offset's height
/// `z`: `z * (2 << zoom)`, rounded as the original's `__ftol` does (add a
/// half, then truncate toward zero). This is the original's catalog
/// preview (0x438ae4 to 0x438b58, read by the old prototype in
/// `legacy-final:crates/sims-render/src/object_preview/software.rs`; the rise
/// at 0x438b12..0x438b20). The lot view rounds the sum instead: 0x437b7e
/// adds `z` to the altitude (0x437b9c..0x437bb8) and 0x4b9991 rises by
/// `__ftol((altitude + z − ground at the moved position) · (2 << zoom) +
/// 0.5)` (0x4b9a28..0x4b9a38), which [`place_moved`] ports; the two
/// agree where the ground is the altitude.
#[cfg(test)]
pub(super) fn sprite_rise(object: [f32; 3], zoom: Zoom) -> i32 {
    let z = sprite_offset(object)[2];
    if z == 0.0 {
        return 0;
    }
    (z * (2 << zoom.level()) as f32 + 0.5).trunc() as i32
}

/// Places a point at fine view position `view` on `level`, `height`
/// terrain steps up (16 near-zoom pixels each): the original projects it
/// at its height rounded to a whole step, then takes its depth anchor
/// (0x4b97ea to 0x4c9ceb).
pub(super) fn place(
    depth: &Depth,
    camera: &Camera,
    view: [i32; 2],
    level: i32,
    height: f32,
) -> Anchor {
    let steps = (height + 0.5).trunc() as i32;
    let rise = steps.saturating_mul(2 << camera.zoom.level());
    let y = camera.project_fine(view, level, 0)[1].saturating_sub(rise);
    depth.anchor(y, height, level)
}

/// The fine position of a draw group sprite that sits `object` away from
/// an object at fine position `position` facing `facing` (data word 1).
/// The position is a float: a held object's slot offset stays exact
/// until here. The offset's x and y are sixteenths of a tile in the
/// object's own frame. The original turns them a quarter turn per two
/// steps of facing and leaves both at 0 for an odd facing (0x439109),
/// then adds them to the object's position and rounds, adding a half and
/// truncating (0x437b7e, 0x4b9991).
pub(super) fn part_fine(position: [f32; 2], facing: i16, object: [f32; 3]) -> [i32; 2] {
    let [mut x, mut y, _] = sprite_offset(object);
    if facing & 1 != 0 {
        [x, y] = [0.0; 2];
    }
    for _ in 0..(i32::from(facing) / 2).rem_euclid(4) {
        (x, y) = (-y, x);
    }
    [
        (position[0] + x + 0.5) as i32,
        (position[1] + y + 0.5) as i32,
    ]
}

/// Projects rotated fine position `view_fine` on `level` using `0x4a9dc7`
/// (and `0x4a9c50`). When `fixed_steps` is `Some(s)`, all four corners of
/// the view tile take height `s` (`0x4a9e9b`, used by `0x4b97ea`). When
/// `None`, the view tile's rotated terrain heights are interpolated across
/// its two triangles (`0x4a9e22`–`0x4a9f90`, used by `0x4b9991`), falling
/// back to `[0; 4]` on the lot's outermost ring or outside it.
pub(super) fn project_fine_terrain(
    camera: &Camera,
    lot: &Lot,
    view_fine: [i32; 2],
    level: i32,
    fixed_steps: Option<u8>,
) -> [i32; 2] {
    let zoom = camera.zoom.level();
    let [vx, vy] = view_fine;
    let [bx, by] = [vx >> 4, vy >> 4];
    let [sx, sy] = [vx & 15, vy & 15];
    let heights = match fixed_steps {
        Some(steps) => [steps; 4],
        None => {
            let tile = camera.unrotate_tile([bx, by]);
            let inner = 1..(lot.size as i32 - 1);
            if inner.contains(&tile[0]) && inner.contains(&tile[1]) {
                let rotation = usize::from(camera.rotation & 3);
                let h = lot.heights[Lot::cell(tile[0] as usize, tile[1] as usize)];
                std::array::from_fn(|n| h[(n + 4 - rotation) & 3])
            } else {
                [0; 4]
            }
        }
    };
    let base = camera.project([bx, by], level, i32::from(heights[1]));
    let shift = zoom + 1;
    let half_w = 8i32 << zoom;
    let h = heights.map(i32::from);
    let (dx, dy) = if sx == sy {
        let dy = (((h[1] - h[3] + 4) << shift) * sx) / 16;
        (0, dy)
    } else if sx > sy {
        let y_edge = (((h[1] - h[2] + 2) << shift) * sx) / 16;
        let y_diag = (((h[1] - h[3] + 4) << shift) * sx) / 16;
        let dy = y_edge + ((y_diag - y_edge) * sy) / sx;
        let x_edge = (half_w * sx) / 16;
        let dx = x_edge - (x_edge * sy) / sx;
        (dx, dy)
    } else {
        let y_edge = (((h[1] - h[0] + 2) << shift) * sy) / 16;
        let y_diag = (((h[1] - h[3] + 4) << shift) * sy) / 16;
        let dy = y_edge + ((y_diag - y_edge) * sx) / sy;
        let x_edge = (half_w * sy) / -16;
        let dx = x_edge - (x_edge * sx) / sy;
        (dx, dy)
    };
    [base[0].saturating_add(dx), base[1].saturating_add(dy)]
}

/// Where on the screen an unheld object at `position` (fine x, fine y,
/// level) stands: the point its draw is placed from (`0x4b9613` ->
/// `0x4b97ea`, as `place_base` places an object, plus `OBJECT_COLUMN`
/// because `camera.origin[0]` is `[0x6f00d0] - 1` fitted to the tile art
/// while objects, people and overhead boxes all project from `[0x6f00d0]`
/// across all four rotations `0..=3` and all three zooms), which the
/// interface draws a person's overhead text from (`[ebx + 0x10]`,
/// `[ebx + 0x14]` at `0x437ea8`).
pub fn object_screen(camera: &Camera, lot: &Lot, position: [i32; 3]) -> [i32; 2] {
    let [x, y, level] = position;
    let altitude = lot.altitude_at([x, y]);
    let steps = (altitude + 0.5).trunc().clamp(0.0, 255.0) as u8;
    let [sx, sy] =
        project_fine_terrain(camera, lot, camera.rotate_fine([x, y]), level, Some(steps));
    [sx.saturating_add(OBJECT_COLUMN), sy]
}

/// Base screen position and depth anchor for an unheld object at unrotated
/// fine position `fine` on `level` with terrain `altitude` (`0x4b9613` ->
/// `0x4b97ea`): projects at the rounded whole terrain step `steps`, then
/// anchors depth from that screen row and exact `altitude`.
pub(super) fn place_base(
    depth: &Depth,
    camera: &Camera,
    lot: &Lot,
    fine: [i32; 2],
    level: i32,
    altitude: f32,
) -> ([i32; 2], Anchor) {
    let steps = (altitude + 0.5).trunc().clamp(0.0, 255.0) as u8;
    let screen = project_fine_terrain(camera, lot, camera.rotate_fine(fine), level, Some(steps));
    let anchor = depth.anchor(screen[1], altitude, level);
    (screen, anchor)
}

/// Screen position and depth anchor for a held object (`0x437fdd`) or an
/// offset draw-group sprite (`0x437b7e`) via `0x4b9991`: projects onto the
/// sloped terrain at `fine` (`0x4a9dc7` with no altitude override), lifts by
/// `((total_z - ground_here) * (2 << zoom) + 0.5).trunc()`, and anchors
/// depth from the resulting screen row and `total_z`.
pub(crate) fn place_moved(
    depth: &Depth,
    camera: &Camera,
    lot: &Lot,
    fine: [i32; 2],
    level: i32,
    total_z: f32,
) -> ([i32; 2], Anchor) {
    let mut screen = project_fine_terrain(camera, lot, camera.rotate_fine(fine), level, None);
    let ground_here = lot.altitude_at(fine);
    let rise = ((total_z - ground_here) * (2 << camera.zoom.level()) as f32 + 0.5).trunc() as i32;
    screen[1] = screen[1].saturating_sub(rise);
    let anchor = depth.anchor(screen[1], total_z, level);
    (screen, anchor)
}

/// Where on the screen a draw group sprite that sits `object` away from
/// an object at `position` facing `facing` is placed, before its pixel
/// offset and rise: the camera's projection of [`part_fine`], on `level`
/// at `ground`. The sprite's x and y offset move it, as they move the
/// object's position (0x437b7e: the original projects the moved
/// position, 0x4b9991).
#[cfg(test)]
pub(super) fn part_screen(
    camera: &Camera,
    position: [f32; 2],
    facing: i16,
    object: [f32; 3],
    level: i32,
    ground: i32,
) -> [i32; 2] {
    let fine = part_fine(position, facing, object);
    camera.project_fine(camera.rotate_fine(fine), level, ground)
}

/// The draw group view (one bit of 1, 4, 16 and 64) for an object facing
/// `facing` (data word 1: 0, 2, 4 or 6), turned by the camera's rotation
/// (the old prototype's reading in `legacy-final:crates/sims-render/src/lib.rs`).
pub fn view_direction(facing: i16, camera: &Camera) -> u32 {
    let bits = (1u32 << (facing & 7)).rotate_left(u32::from(camera.rotation & 3) * 2);
    (bits & 255) | (bits >> 8)
}

/// The wall an object in a wall stands in. A door or window faces along
/// its placement bit (data word 13) turned by its facing (data word 1),
/// as the original's 0x4358c3 does (the old prototype's `normal` in
/// `legacy-final:crates/sims-sim/src/lot_presenter/object_cutaway.rs`).
pub(super) fn object_edge(position: [i32; 3], data: &[i16]) -> Option<Edge> {
    let placement = data.get(13).copied().unwrap_or(0) as u16;
    let facing = data.get(1).copied().unwrap_or(0);
    let bit: u16 = match placement & 5 {
        1 => 2,
        4 => 8,
        _ => return None,
    };
    let turn = (i32::from(facing) / 2).rem_euclid(4) as u32;
    let normal = ((bit << turn) | (bit >> (4 - turn))) & 15;
    let [x, y] = [position[0] >> 4, position[1] >> 4];
    let (a, b) = match normal {
        1 => ([x, y], [x, y + 1]),
        2 => ([x, y], [x + 1, y]),
        4 => ([x + 1, y], [x + 1, y + 1]),
        8 => ([x, y + 1], [x + 1, y + 1]),
        _ => return None,
    };
    Some(edge(a, b))
}
