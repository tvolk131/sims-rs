//! Tests for drawing people on the lot.

use super::parts::{SHOWN_FROM_BELOW, draw_lot_part};
use super::room_lamps::{FULL_SIDE, LAMP_HEIGHT, ROOM_LAMPS};
use super::*;
use sims_render::{Walls, Zoom};
use sims_sim::animator::Animator;

mod caches;
mod canvas;
mod held;
mod levels_placement;
mod lighting;

fn camera(zoom: Zoom, rotation: u8) -> Camera {
    Camera {
        zoom,
        rotation,
        level: 2,
        origin: [400, -300],
        walls: Walls::Up,
        focus: Default::default(),
    }
}
