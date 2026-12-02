//! Control rectangles at `800×600`, scaled or centered for the viewport.

use super::*;

/// Computed layout rectangles for both Create-a-Family screens at a given
/// frame size, including compact reflow below `800×600`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CafLayout {
    pub canvas: Rect,
    pub compact: bool,

    // Family screen
    pub family_title_pos: [i32; 2],
    pub family_name_label_right: [i32; 2],
    pub family_name_field: Rect,
    pub family_roster_well: Rect,
    pub family_slots: [Rect; MAX_MEMBERS],
    pub family_bio_label_pos: [i32; 2],
    pub family_bio_field: Rect,
    pub family_add: Rect,
    pub family_delete: Rect,
    pub family_edit: Rect,
    pub family_done: Rect,
    pub family_cancel: Rect,

    // Create-a-Sim screen
    pub sim_title_pos: [i32; 2],
    pub sim_name_label_right: [i32; 2],
    pub sim_name_field: Rect,
    pub personality_heading_pos: [i32; 2],
    pub personality_well: Rect,
    pub trait_label_right_x: i32,
    pub trait_sliders: [Rect; 5],
    pub zodiac_rect: Rect,
    pub remaining_points_rect: Rect,
    pub sim_child: Rect,
    pub sim_adult: Rect,
    pub sim_light: Rect,
    pub sim_medium: Rect,
    pub sim_dark: Rect,
    pub sim_male: Rect,
    pub sim_female: Rect,
    /// Viewport rectangle where Track 5's `sims-people` 3D turntable renders.
    pub preview_rect: Rect,
    pub head_prev: Rect,
    pub head_next: Rect,
    pub body_prev: Rect,
    pub body_next: Rect,
    pub rotate_left: Rect,
    pub rotate_right: Rect,
    pub sim_bio_label_pos: [i32; 2],
    pub sim_bio_field: Rect,
    pub sim_done: Rect,
    pub sim_cancel: Rect,

    // Modal confirmation dialog
    pub dialog_rect: Rect,
    pub dialog_primary: Rect,
    pub dialog_secondary: Rect,
}

impl CafLayout {
    /// Computes the CAF layout for a frame of `width × height` pixels.
    ///
    /// At `width >= 800 && height >= 600`, all coordinates match Complete
    /// Collection 1.91's native `800×600` layout centered in the frame. Below
    /// `800×600`, rectangles scale cleanly into the available viewport.
    pub fn compute(width: u32, height: u32) -> Self {
        let fw = i32::try_from(width).unwrap_or(BASE_WIDTH).max(1);
        let fh = i32::try_from(height).unwrap_or(BASE_HEIGHT).max(1);
        let compact = fw < BASE_WIDTH || fh < BASE_HEIGHT;

        let (ox, oy, sw, sh) = if compact {
            (0, 0, fw, fh)
        } else {
            (
                (fw - BASE_WIDTH) / 2,
                (fh - BASE_HEIGHT) / 2,
                BASE_WIDTH,
                BASE_HEIGHT,
            )
        };

        let map_x =
            |x: i32| -> i32 { ox + (i64::from(x) * i64::from(sw) / i64::from(BASE_WIDTH)) as i32 };
        let map_y =
            |y: i32| -> i32 { oy + (i64::from(y) * i64::from(sh) / i64::from(BASE_HEIGHT)) as i32 };
        let map_rect = |x: i32, y: i32, w: i32, h: i32| -> Rect {
            let x0 = map_x(x);
            let y0 = map_y(y);
            let x1 = map_x(x + w);
            let y1 = map_y(y + h);
            Rect::new(x0, y0, (x1 - x0).max(1), (y1 - y0).max(1))
        };

        let mut family_slots = [Rect::default(); MAX_MEMBERS];
        for (i, slot) in family_slots.iter_mut().enumerate() {
            let col = (i % 4) as i32;
            let row = (i / 4) as i32;
            *slot = map_rect(108 + col * 118, 126 + row * 130, 82, 86);
        }

        let mut trait_sliders = [Rect::default(); 5];
        for (i, slider) in trait_sliders.iter_mut().enumerate() {
            *slider = map_rect(229, 131 + i as i32 * 32, 60, 25);
        }

        Self {
            canvas: Rect::new(ox, oy, sw, sh),
            compact,

            family_title_pos: [map_x(400), map_y(12)],
            family_name_label_right: [map_x(250), map_y(55)],
            family_name_field: map_rect(263, 47, 274, 33),
            family_roster_well: map_rect(69, 100, 514, 312),
            family_slots,
            family_bio_label_pos: [map_x(72), map_y(418)],
            family_bio_field: map_rect(69, 436, 514, 78),
            family_add: map_rect(593, 103, 139, 103),
            family_delete: map_rect(594, 208, 149, 99),
            family_edit: map_rect(594, 311, 137, 99),
            family_done: map_rect(149, 533, 110, 52),
            family_cancel: map_rect(543, 533, 149, 52),

            sim_title_pos: [map_x(400), map_y(12)],
            sim_name_label_right: [map_x(250), map_y(55)],
            sim_name_field: map_rect(263, 47, 274, 33),
            personality_heading_pos: [map_x(191), map_y(92)],
            personality_well: map_rect(79, 118, 224, 222),
            trait_label_right_x: map_x(221),
            trait_sliders,
            zodiac_rect: map_rect(129, 290, 120, 20),
            remaining_points_rect: map_rect(117, 342, 149, 25),
            sim_child: map_rect(406, 111, 92, 90),
            sim_adult: map_rect(497, 101, 57, 100),
            sim_light: map_rect(396, 202, 55, 71),
            sim_medium: map_rect(452, 202, 46, 71),
            sim_dark: map_rect(499, 202, 57, 71),
            sim_male: map_rect(400, 274, 98, 111),
            sim_female: map_rect(499, 274, 57, 121),
            preview_rect: map_rect(618, 145, 100, 220),
            head_prev: map_rect(597, 160, 18, 34),
            head_next: map_rect(714, 160, 18, 34),
            body_prev: map_rect(580, 291, 18, 34),
            body_next: map_rect(729, 291, 18, 34),
            rotate_left: map_rect(580, 344, 36, 28),
            rotate_right: map_rect(714, 344, 36, 28),
            sim_bio_label_pos: [map_x(28), map_y(393)],
            sim_bio_field: map_rect(16, 422, 764, 97),
            sim_done: map_rect(149, 536, 105, 48),
            sim_cancel: map_rect(543, 536, 137, 48),

            dialog_rect: map_rect(216, 211, 368, 177),
            dialog_primary: map_rect(281, 336, 94, 33),
            dialog_secondary: map_rect(425, 336, 94, 33),
        }
    }
}
