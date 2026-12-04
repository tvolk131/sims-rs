//! The Goths' lot booted and run by the simulation (`sims_vm::boot::Lot`),
//! with its people drawn from the state it reaches as it runs. Needs
//! `SIMS_INSTALL`; skipped when it is unset. Nothing from the game is
//! kept.

use sims_people::lot::NEAR_PIXELS_PER_UNIT;
use sims_people::raster::Target;
use sims_people::raster::{Camera, Canvas};
use sims_people::{
    Assets, Body, Cast, Library, People, Player, View, base_clip, placement, residents_of,
};
use sims_render::{Camera as LotCamera, Walls, Zoom};
use sims_sim::World;
use sims_vm::boot::{Frames, Lot, StepError};
use std::collections::BTreeMap;
use std::path::PathBuf;

mod benches_and_caches;
mod bobs_and_highlights;
mod held_bones;
mod lot_view;
mod outfits_and_offsets;
mod poses_and_light;
mod rel_portrait;

fn install() -> Option<PathBuf> {
    match std::env::var_os("SIMS_INSTALL") {
        Some(root) => Some(PathBuf::from(root)),
        None => {
            eprintln!("SIMS_INSTALL is not set; skipping the booted lot test");
            None
        }
    }
}

fn fixture_house(root: &std::path::Path) -> PathBuf {
    root.join("UserData/Houses/House05.iff")
}

const BACKGROUND: [u8; 4] = [0, 0, 0, 255];

/// Ticks between the states drawn.
const EVERY: u32 = 30;

/// More ticks than the boot runs today; the test stops there if the
/// simulation gets that far.
const LAST: u32 = 3000;

/// How many pixels of `canvas` differ from `base`, within `area` (left,
/// top, right, bottom; all of it when None).
fn changed(
    base: &sims_render::Canvas,
    canvas: &sims_render::Canvas,
    area: Option<[i32; 4]>,
) -> usize {
    let [l, t, r, b] = area.unwrap_or([0, 0, base.width as i32, base.height as i32]);
    (t.max(0)..b.min(base.height as i32))
        .flat_map(|y| (l.max(0)..r.min(base.width as i32)).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let i = y as usize * base.width + x as usize;
            base.color[i] != canvas.color[i]
        })
        .count()
}

/// Every pixel of `canvas`, as (x, y).
fn pixels(canvas: &sims_render::Canvas) -> impl Iterator<Item = (i32, i32)> + use<> {
    let [w, h] = [canvas.width as i32, canvas.height as i32];
    (0..h).flat_map(move |y| (0..w).map(move |x| (x, y)))
}
