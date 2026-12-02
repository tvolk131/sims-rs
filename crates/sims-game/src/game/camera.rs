//! Where the camera centres, lot points on screen, scroll limits, zooming and rotating, and the viewport.

use super::*;

/// The fine `[x, y, level]` position `0x434ced` centres on: for a
/// multi-tile object (`0x4071a3`), starts at the lead tile (`parent`, or
/// `id` itself when `parent == 0`), walks `world.next_parts`, and averages
/// the parts' `x` and `y` coordinates by signed integer division toward
/// zero while keeping `object.position[2]` as the level.
pub(super) fn centre_position(world: &sims_sim::World, id: u16) -> Option<[i32; 3]> {
    let object = world.objects.get(&id)?;
    let level = object.position[2];
    let Some(part) = &object.multipart else {
        return Some(object.position);
    };
    let lead = u16::try_from(part.parent)
        .ok()
        .filter(|&p| p != 0 && world.objects.contains_key(&p))
        .unwrap_or(id);
    let mut sum_x = 0i64;
    let mut sum_y = 0i64;
    let mut count = 0i64;
    let mut visited = Vec::new();
    let mut current = Some(lead);
    while let Some(part_id) = current {
        if visited.contains(&part_id) {
            break;
        }
        let Some(tile) = world.objects.get(&part_id) else {
            break;
        };
        visited.push(part_id);
        sum_x += i64::from(tile.position[0]);
        sum_y += i64::from(tile.position[1]);
        count += 1;
        current = world.next_parts.get(&part_id).copied();
    }
    if count == 0 {
        return Some(object.position);
    }
    Some([(sum_x / count) as i32, (sum_y / count) as i32, level])
}

/// The screen point of a fine lot position (`0x4a9dc7` → `0x4a9c50`),
/// narrowing rotated tile coordinates to signed bytes (`0x4a9c5c..0x4a9c71`)
/// while preserving the low 4-bit sub-tile offset, worked out from the lot's
/// own corner and then moved by the origin.
pub(super) fn lot_point(camera: &Camera, lot: &sims_render::Lot, position: [i32; 3]) -> [i32; 2] {
    lot_point_with(camera, lot, position, false)
}

/// The screen point of the top corner of the tile `position` stands on,
/// after rotation, at its altitude (0x434f58, 0x479567 and 0x4b3d45 →
/// 0x4b3c88 on the tile's lattice point).
pub(super) fn tile_vertex_point(
    camera: &Camera,
    lot: &sims_render::Lot,
    position: [i32; 3],
) -> [i32; 2] {
    lot_point_with(camera, lot, position, true)
}

fn lot_point_with(
    camera: &Camera,
    lot: &sims_render::Lot,
    position: [i32; 3],
    whole_tile: bool,
) -> [i32; 2] {
    let rotated = sound::rotate_object_fine(camera, [position[0], position[1]]);
    let rotated = if whole_tile {
        [rotated[0] & !15, rotated[1] & !15]
    } else {
        rotated
    };
    let tile = [
        i32::from((rotated[0] >> 4) as i8),
        i32::from((rotated[1] >> 4) as i8),
    ];
    let narrowed = [
        (tile[0] << 4) | (rotated[0] & 15),
        (tile[1] << 4) | (rotated[1] & 15),
    ];
    let corners = sound::tile_corners(lot, camera, tile);
    let at = sound::fine_point_with_heights(
        &Camera {
            origin: [0, 0],
            ..*camera
        },
        narrowed,
        position[2],
        corners,
    );
    [
        at[0].saturating_add(camera.origin[0]),
        at[1].saturating_add(camera.origin[1]),
    ]
}

/// The house view's camera origin scroll limits `([min_x, max_x], [min_y, max_y])`
/// for `lot`, `camera`, and viewport `view_size` (`0x4a9fa9`, using the
/// diagonal height extrema `0x4b0615` and rotated lot bounds `0x4791a6`).
pub(crate) fn scroll_limits(
    lot: &sims_render::Lot,
    camera: &Camera,
    view_size: [i32; 2],
) -> ([i32; 2], [i32; 2]) {
    let size = lot.size as i32;
    let zoom = camera.zoom.level();
    let tile_w = camera.zoom.tile_width();
    let half_w = tile_w / 2;
    let tile_h = camera.zoom.tile_height();
    let half_h = tile_h / 2;
    let floor_h = camera.zoom.floor_height();
    let [view_w, view_h] = view_size;

    let inner_tiles = (size - 2).max(0);
    let span_x = inner_tiles * tile_w;
    let (mut min_x, mut max_x) = if view_w < span_x {
        ((span_x / -2 - half_w) + view_w, span_x / 2 + tile_w)
    } else {
        (view_w / 2, view_w / 2)
    };

    // Diagonal height extrema across the active lot (0x4b0615): indexed by
    // rotated `rx + ry` in `0..128`.
    let b = sound::lot_bounds(lot, camera);
    let (min_rx, min_ry) = (b[0], b[2]);
    let mut max_h = [0u8; 128];
    let mut min_h = [0x40u8; 128];
    for y in 0..size {
        for x in 0..size {
            let rx = x + min_rx;
            let ry = y + min_ry;
            let diag = (rx + ry) as usize;
            if diag < 128 {
                for h in sound::raw_tile_corners(lot, camera, [rx, ry]) {
                    max_h[diag] = max_h[diag].max(h);
                    min_h[diag] = min_h[diag].min(h);
                }
            }
        }
    }

    let mut top_adjust = 0i32;
    if size > 2 {
        let (mut rx, mut ry) = (1 + min_rx, 1 + min_ry);
        for step in 1..(size - 1) {
            let diag = (rx + ry) as usize;
            let val = (i32::from(max_h[diag]) << (zoom + 1)) - half_h * step;
            top_adjust = top_adjust.max(val);
            rx += 1;
            ry += 1;
        }
    }
    let mut max_y = top_adjust + floor_h * 2;

    let mut min_y = (view_h - tile_h * 2) - inner_tiles * tile_h;
    if size > 2 {
        let mut bottom_adjust = i32::MAX;
        let (mut rx, mut ry) = (size - 2 + min_rx, size - 2 + min_ry);
        for step in 1..(size - 1) {
            let diag = (rx + ry) as usize;
            let val = half_h * step - (i32::from(min_h[diag]) << (zoom + 1));
            bottom_adjust = bottom_adjust.min(val);
            rx -= 1;
            ry -= 1;
        }
        min_y -= bottom_adjust;
    }

    let shift_x = (min_rx - min_ry) * half_w;
    let shift_y = (min_ry + min_rx) * half_h;
    min_x -= shift_x;
    max_x -= shift_x;
    min_y -= shift_y;
    max_y -= shift_y;
    ([min_x, max_x], [min_y, max_y])
}

/// How far above its feet a centred person is (0x434d64 to 0x434da7):
/// 2 √6 (single precision, 0x434df6) times 2.0 (1/3 times 6, single)
/// times 2 to the power of the zoom plus one, cut toward zero, halved.
pub(super) fn person_rise(zoom: u32) -> i32 {
    let rise = (2.0 * 6f64.sqrt()) as f32 * 2.0 * (1u32 << (zoom + 1)) as f32;
    rise as i32 / 2
}

/// Rotates a fine lot/view coordinate about `1023` (`0x47bc1f` with `0x400`).
fn rotate_fine_1023([x, y]: [i32; 2], turns: u8) -> [i32; 2] {
    let m: i32 = 1023;
    match turns & 3 {
        1 => [m.wrapping_sub(y), x],
        2 => [m.wrapping_sub(x), m.wrapping_sub(y)],
        3 => [y, m.wrapping_sub(x)],
        _ => [x, y],
    }
}

/// Applies `Move::ZoomIn`, `Move::ZoomOut`, or `Move::Rotate` using the
/// original's terrain-aware screen-centre anchor on the displayed floor
/// (`0x4a7c1f..0x4a7d2e` for zoom, `0x4a7e89..0x4a7f94` for rotation):
///
/// 1. Picks the view-rotated fine ground point at the active house viewport's
///    midpoint (`0x4a7b58`) using the native origin column (`origin[0] + 1`).
/// 2. Cuts it to a signed-byte tile (`0x433067`) and checks the rotated lot's
///    interior bounds (`0x434cb7`); if outside, falls back to the tile
///    `[(size / 4) + min_x, (size / 4) + min_y]` converted to its fine centre
///    `((t << 4) | 8)` (`0x4a7dec`, `0x434c98`).
/// 3. Updates zoom (or un-rotates by `(-old) & 3`, updates rotation, and
///    re-rotates by `new` via `0x47bc1f` about `1023`).
/// 4. Recenters via `0x4a7996` (`on_lot` check `0x4a7af0`, terrain-aware
///    projection on `camera.level` via `fine_point_with_heights`, clamping to
///    `scroll_limits` and `(x + 1) & !3` alignment at `0x4a81cc`).
pub(super) fn native_zoom_or_rotate(
    lot: &sims_render::Lot,
    camera: &mut Camera,
    viewport: [i32; 2],
    command: Move,
) -> bool {
    let before = *camera;
    let next_zoom = match command {
        Move::ZoomIn => {
            let next = camera.zoom.zoom_in();
            if next == camera.zoom {
                return false;
            }
            Some(next)
        }
        Move::ZoomOut => {
            let next = camera.zoom.zoom_out_on(lot.house);
            if next == camera.zoom {
                return false;
            }
            Some(next)
        }
        Move::Rotate(_) => None,
        _ => return false,
    };

    let mut native = *camera;
    native.origin[0] = native.origin[0].saturating_add(pick::ORIGIN_COLUMN);
    let mut fine = match sims_render::screen_centre_pick(lot, &native, viewport) {
        Some(fine) => fine,
        None => return false,
    };
    let [tx, ty] = [
        i32::from((fine[0] >> 4) as i8),
        i32::from((fine[1] >> 4) as i8),
    ];
    let b = sound::lot_bounds(lot, &native);
    let inside = tx > b[0] && tx < b[1] && ty > b[2] && ty < b[3];
    if !inside {
        let quarter = (lot.size as i32 / 4) as i8;
        let fx = i32::from(quarter.wrapping_add(b[0] as i8));
        let fy = i32::from(quarter.wrapping_add(b[2] as i8));
        fine = [(fx << 4) | 8, (fy << 4) | 8];
    }

    if let Some(zoom) = next_zoom {
        native.zoom = zoom;
    } else if let Move::Rotate(clockwise) = command {
        let unrotated = rotate_fine_1023(fine, (4 - (native.rotation & 3)) & 3);
        native.rotation = (native.rotation + if clockwise { 1 } else { 3 }) & 3;
        fine = rotate_fine_1023(unrotated, native.rotation);
    }

    // 0x4a7af0 narrows the rotated tile coordinates to signed bytes (`movsx al/dl`)
    // before checking lot bounds, and 0x4a9dc7 → 0x4a9c50 projects the narrowed tile
    // plus the low 4-bit fractional offset.
    let b = sound::lot_bounds(lot, &native);
    let [rx, ry] = [
        i32::from((fine[0] >> 4) as i8),
        i32::from((fine[1] >> 4) as i8),
    ];
    if rx >= b[0] && rx <= b[1] && ry >= b[2] && ry <= b[3] {
        let narrowed_fine = [(rx << 4) | (fine[0] & 15), (ry << 4) | (fine[1] & 15)];
        let corners = sound::tile_corners(lot, &native, [rx, ry]);
        // 0x4a79fd projects using the current native origin and sign-extends the
        // 16-bit screen coordinates before `0x4a7a23..0x4a7a47` computes
        // `current_origin + (middle - screen_point)`.
        let at = sound::fine_point_with_heights(&native, narrowed_fine, native.level, corners);
        let middle = [viewport[0] / 2, viewport[1] / 2];
        let target = [
            native.origin[0].saturating_add(middle[0].saturating_sub(at[0])),
            native.origin[1].saturating_add(middle[1].saturating_sub(at[1])),
        ];
        let ([min_x, max_x], [min_y, max_y]) = scroll_limits(lot, &native, viewport);
        let native_x = target[0].max(min_x).min(max_x).wrapping_add(1) & !3;
        let clamped_y = target[1].max(min_y).min(max_y);
        native.origin = [native_x, clamped_y];
    }

    camera.zoom = native.zoom;
    camera.rotation = native.rotation;
    camera.origin = [
        native.origin[0].saturating_sub(pick::ORIGIN_COLUMN),
        native.origin[1],
    ];
    if camera.zoom != before.zoom {
        let built = before.focus.masks_built_at.unwrap_or(before.zoom);
        camera.focus.masks_built_at = (built != camera.zoom).then_some(built);
    }
    if camera.rotation != before.rotation {
        camera.focus.masks_built_at = None;
    }
    *camera != before
}

/// The active 3D house viewport size (`0x49ae5e`, `0x4f4b43`, `0x4d363b`,
/// `0x53b2eb` → `0x4b136b` → `0x49b0bf` → `0x5cf1b6`): full canvas when the
/// bottom strip is closed, and `height - STRIP` (`height - 150 + 50` from the
/// shared 150-pixel panel container at `0x4f4b43`) when the strip is open in
/// Live, Build, Buy, or Options mode.
pub(super) fn viewport_for_controls(
    size: [i32; 2],
    controls: &sims_ui::hud::Controls,
) -> (u32, u32) {
    let [w, h] = size.map(|n| n.max(1));
    let strip = if controls.expanded {
        sims_ui::hud::STRIP
    } else {
        0
    };
    (w as u32, (h - strip).max(1) as u32)
}
