//! Window size, pointer input, pie menus, selection and centring the view.

use super::*;

mod answers;
mod camera;
mod hover;
mod pie_keys;
mod pie_menu;
mod press;
mod release;

pub use pie_keys::PieKey;
pub(in crate::game) use pie_keys::PieRepress;

/// The camera origin that brings screen point `at` (drawn with
/// `camera`) to the middle of `view_size`, clamped to the original's
/// scroll limits (`0x4a9fa9`) and x-aligned via `(x + 1) & !3`
/// (`0x4a81cc`).
pub(super) fn centred_origin(
    lot: &sims_render::Lot,
    camera: &Camera,
    at: [i32; 2],
    view_size: [i32; 2],
) -> [i32; 2] {
    let middle = [view_size[0] / 2, view_size[1] / 2];
    // 0x4a7777 starts from the original's origin, one column right of
    // `Camera::origin`, so the alignment below rounds the same value.
    let origin = [
        camera.origin[0].saturating_add(pick::ORIGIN_COLUMN),
        camera.origin[1],
    ];
    let target = [
        origin[0].saturating_add(middle[0].saturating_sub(at[0])),
        origin[1].saturating_add(middle[1].saturating_sub(at[1])),
    ];
    let ([min_x, max_x], [min_y, max_y]) = scroll_limits(lot, camera, view_size);
    let native_x = target[0].max(min_x).min(max_x).wrapping_add(1) & !3;
    let clamped_x = native_x.saturating_sub(pick::ORIGIN_COLUMN);
    let clamped_y = target[1].max(min_y).min(max_y);
    [clamped_x, clamped_y]
}
