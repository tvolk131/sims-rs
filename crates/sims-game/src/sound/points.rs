//! Where sounds are: the sources, the screen, the lot's bounds and tile corners, object and fine points, and the speed register.

use super::*;

/// Field 14's answer for a motive: the motive times the single 0.1 on
/// the FPU, cut toward zero (`__ftol`).
pub fn tenth(motive: f32) -> i32 {
    (F32::from_f32(motive).ext() * TENTH.ext()).to_i32_truncate()
}

/// The original's answers to `getsrcdatafield` for every object on the
/// lot (0x570e61; `sims_audio::sources` lists them). A word the object
/// does not have reads as 0.
pub fn sources(world: &World) -> Snapshot {
    let hour = i32::from(world.globals.first().copied().unwrap_or(0));
    // 0x466fcc then 0x46810a: the room's half tiles over 2, as `idiv`.
    let room_tiles = |room: Option<i16>| {
        room.and_then(|id| world.rooms.rooms.get(&id))
            .map_or(NO_ROOM, |room| room.half_tiles / 2)
    };
    let mut absent = [0; FIELDS];
    absent[4] = hour;
    absent[13] = room_tiles(None);
    let objects = world
        .objects
        .values()
        .map(|object| {
            let mut answers = [0; FIELDS];
            answers[4] = hour;
            answers[13] = room_tiles(object.data.get(ROOM).copied());
            if let Some(person) = &object.person {
                let word = |i: usize| i32::from(person.data.get(i).copied().unwrap_or(0));
                answers[0] = if word(FLAGS) & 0b1100 != 0 {
                    1000
                } else if word(AGE) < 12 {
                    2
                } else {
                    word(GENDER)
                };
                answers[1] = word(AGE);
                for (field, i) in TENTHS {
                    answers[field] = word(i) / 10;
                }
                answers[14] = tenth(person.motives.get(MOTIVE).copied().unwrap_or(0.0));
            }
            (i32::from(object.id), answers)
        })
        .filter(|(id, _)| *id > 0)
        .collect();
    let positions = world
        .objects
        .values()
        .map(|object| (i32::from(object.id), object.position))
        .filter(|(id, _)| *id > 0)
        .collect();
    Snapshot {
        objects,
        absent,
        positions,
        screen: BTreeMap::new(),
        lot: world.globals.get(10).copied().unwrap_or(0),
    }
}

/// Where each object on the lot is on a screen `size` pixels wide and
/// high, through `camera`, as the original's sound code asks the view
/// (0x570e09): the object's fine position rotated into the view about
/// 1023, not the drawing's 1024 (0x47bc1f), then projected on its level
/// with the tile's terrain heights ([`object_point_on_lot`]). Empty for a
/// camera so far off that its arithmetic would overflow, which no view
/// the controls make comes near.
pub fn screen(
    world: &World,
    lot: &sims_render::Lot,
    camera: &Camera,
    size: [i32; 2],
) -> BTreeMap<i32, Projection> {
    if camera.origin.iter().any(|n| n.unsigned_abs() >= 1 << 26) {
        return BTreeMap::new();
    }
    world
        .objects
        .values()
        .filter(|object| object.id > 0)
        .map(|object| {
            let at = object_point_on_lot(camera, lot, object.position);
            let view = Projection {
                at,
                screen: size,
                zoom: camera.zoom.level() as i32,
                shown_level: camera.level,
            };
            (i32::from(object.id), view)
        })
        .collect()
}

/// The active lot's rotated tile bounds `[min_x, max_x, min_y, max_y]`
/// (0x4791a6).
pub(crate) fn lot_bounds(lot: &sims_render::Lot, camera: &Camera) -> [i32; 4] {
    if lot.size == 0 {
        return [0; 4];
    }
    let last = lot.size as i32 - 1;
    let a = camera.rotate_tile([0, 0]);
    let b = camera.rotate_tile([last, last]);
    [
        a[0].min(b[0]),
        a[0].max(b[0]),
        a[1].min(b[1]),
        a[1].max(b[1]),
    ]
}

/// A view tile's four corner terrain heights in view order (0x479567,
/// corner table 0x6c4ebc: left, top, right, bottom). Returns `[0; 4]` if
/// the unrotated tile is outside the lot.
pub(crate) fn raw_tile_corners(
    lot: &sims_render::Lot,
    camera: &Camera,
    view_tile: [i32; 2],
) -> [u8; 4] {
    let [x, y] = camera.unrotate_tile(view_tile);
    if !lot.contains(x, y) {
        return [0; 4];
    }
    let h = lot.heights[sims_render::Lot::cell(x as usize, y as usize)];
    let rotation = usize::from(camera.rotation & 3);
    std::array::from_fn(|n| h[(n + 4 - rotation) & 3])
}

/// A view tile's four corner terrain heights as `0x4a9c50` and `0x4a9dc7`
/// read them: [`raw_tile_corners`] on the lot's inner tiles
/// (`min_x + 1..=max_x - 1`, `min_y + 1..=max_y - 1`), and `[0; 4]` on
/// the border or off the lot.
pub fn tile_corners(lot: &sims_render::Lot, camera: &Camera, view_tile: [i32; 2]) -> [i32; 4] {
    if lot.size < 3 {
        return [0; 4];
    }
    let b = lot_bounds(lot, camera);
    if view_tile[0] <= b[0] || view_tile[0] >= b[1] || view_tile[1] <= b[2] || view_tile[1] >= b[3]
    {
        return [0; 4];
    }
    raw_tile_corners(lot, camera, view_tile).map(i32::from)
}

/// Rotates a fine lot position into view coordinates about 1023, as
/// `0x47bc1f` does with `param_4 = 0x400`.
pub(crate) fn rotate_object_fine(camera: &Camera, [x, y]: [i32; 2]) -> [i32; 2] {
    let m: i32 = 1023;
    match camera.rotation & 3 {
        1 => [m.wrapping_sub(y), x],
        2 => [m.wrapping_sub(x), m.wrapping_sub(y)],
        3 => [y, m.wrapping_sub(x)],
        _ => [x, y],
    }
}

/// The screen point of an object at `position` (fine, fine, level) on flat
/// ground, as the original's view works it out (0x4071a3, 0x47bc1f,
/// 0x4a9dc7): the fine position rotated into the view about 1023, not
/// the drawing's 1024, then projected on its level by [`fine_point`].
pub fn object_point(camera: &Camera, position: [i32; 3]) -> [i32; 2] {
    let [x, y, level] = position;
    fine_point(camera, rotate_object_fine(camera, [x, y]), level)
}

/// The screen point of an object at `position` (fine, fine, level) on
/// `lot`, including the tile's terrain heights (0x4071a3, 0x47bc1f,
/// 0x4a9dc7, 0x479567).
pub fn object_point_on_lot(
    camera: &Camera,
    lot: &sims_render::Lot,
    position: [i32; 3],
) -> [i32; 2] {
    let [x, y, level] = position;
    let rotated = rotate_object_fine(camera, [x, y]);
    let tile = [rotated[0] >> 4, rotated[1] >> 4].map(|n| i32::from(n as i16));
    let corners = tile_corners(lot, camera, tile);
    fine_point_with_heights(camera, rotated, level, corners)
}

/// The screen point of a fine view position on `level` on flat ground, as
/// the original's view works it out (0x4a9dc7): see
/// [`fine_point_with_heights`].
pub fn fine_point(camera: &Camera, fine: [i32; 2], level: i32) -> [i32; 2] {
    fine_point_with_heights(camera, fine, level, [0; 4])
}

/// The screen point of a fine view position on `level`, as the
/// original's view works it out (0x4a9dc7, 0x4a9c50): the tile's top
/// corner is projected at `corners[1]` and cut to 16 bits each way, then
/// each part of the step across the tile (slanted by `corners`, in view
/// order: left, top, right, bottom) is cut toward zero on its own and
/// added in 16 bits. The result can be a pixel off the drawing's
/// [`Camera::project_fine`].
pub fn fine_point_with_heights(
    camera: &Camera,
    [x, y]: [i32; 2],
    level: i32,
    corners: [i32; 4],
) -> [i32; 2] {
    let shift = camera.zoom.level();
    let [tx, ty] = [x >> 4, y >> 4].map(|n| i32::from(n as i16));
    let [fx, fy] = [x & 15, y & 15];
    let [cx, cy] = camera
        .project([tx, ty], level, corners[1])
        .map(|n| n as i16);
    // Down the tile, (top - corner + 2) or (top - bottom + 4) steps of
    // the zoom's half tile, for a part `f` of 16 (0x4a9dc7).
    let down = |steps: i32, f: i32| (steps << (shift + 1)) * f / 16;
    let across = 8 << shift;
    let (dx, dy) = if fx == fy {
        (0, down(corners[1] - corners[3] + 4, fx))
    } else if fx > fy {
        let side = down(corners[1] - corners[2] + 2, fx);
        let diagonal = down(corners[1] - corners[3] + 4, fx);
        let right = across * fx / 16;
        (right - right * fy / fx, (diagonal - side) * fy / fx + side)
    } else {
        let side = down(corners[1] - corners[0] + 2, fy);
        let diagonal = down(corners[1] - corners[3] + 4, fy);
        let left = across * fy / -16;
        (left - left * fx / fy, (diagonal - side) * fx / fy + side)
    };
    [
        i32::from(cx.wrapping_add(dx as i16)),
        i32::from(cy.wrapping_add(dy as i16)),
    ]
}

/// The value the sound scripts' speed register (`SimSpeed`, 100) takes
/// for the game's speed `level` (global 16): 0 up to 800, 1 up to 960 and
/// 2 above. The original's sound event handler buckets the speed so
/// (0x573686..0x5736a0) before it sets the register (0x5736a9 →
/// 0x57cd9b): 0 at normal speed (760), 1 at fast (924), 2 at ultra (994)
/// and at the idle loop's 1000.
pub fn speed_register(level: i16) -> i32 {
    if level > 960 {
        2
    } else if level > 800 {
        1
    } else {
        0
    }
}
