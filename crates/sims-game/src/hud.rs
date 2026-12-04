//! The live-mode control panel (`sims-ui`) over the lot, read from the
//! running world each frame, the selected Sim's queue of actions, and
//! the dialog the world waits on.
//!
//! The panel turns presses into `sims_ui` commands; [`Hud::press`] hands
//! them to the game, which carries out what it can.

use crate::menu::{Menu, Release};
use crate::pace::Pace;
use crate::view::View;
use sims_content::ui_graphics::{US_ENGLISH, UiGraphics};
use sims_content::{ArchivePool, BuyLabels, Catalog, Index, Install, Neighborhood};
use sims_render::{Assets, Canvas, Walls, Zoom};
use sims_sim::World;
use sims_ui::art::Art;
use sims_ui::balloon::{self, Balloon, BalloonFadeState, Help, Texts};
use sims_ui::build::{
    self, BuildCatalog, BuildLayout, BuildState, BuildSubtoolAction, BuildSwatches,
    BuildWidgetKind, TerrainSubtool,
};
use sims_ui::buy::{
    self, BuyCatalog, BuyLayout, BuyState, BuyWidgetKind, RatingLabels, SellInfo, SellLabels,
};
use sims_ui::camera::{
    self, CameraButton, CameraCommand, CameraLayout, CameraPanel, CameraState, CameraStrings,
};
use sims_ui::cheat_console::CheatConsole;
use sims_ui::command::{
    BuildItemId, Command, Mode, OptionsAction, Panel as UiPanel, VolumeChannel, Walls as UiWalls,
};
use sims_ui::dialog::{self, DialogFadeState, DialogState, Labels, Message};
use sims_ui::dialog_timer::{self, AutoAnswer};
use sims_ui::frame::{Frame, Rect};
use sims_ui::house;
use sims_ui::household::{Acquaintances, Careers, Faces, Fame, Snapshot};
use sims_ui::hud::{self, Controls, Item, Selected};
use sims_ui::interface_clock::InterfaceClock;
use sims_ui::needs_history::{Arrows, NeedsTrend, PanelFrame};
use sims_ui::options::{self, OptionsTexts};
use sims_ui::overhead::{self, Overhead};
use sims_ui::pie;
use sims_ui::queue::{Queue, QueueSlideState, QueueTooltips};
use sims_ui::thumbnail::{self, Thumbnails};
use sims_vm::SoundEvent;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

mod camera_strip;
mod catalogs;
mod dialog_input;
#[cfg(test)]
pub(crate) use dialog_input::KEY_PRESS_US;
use dialog_input::KeyPress;
mod draw;
mod household;
mod interface;
mod open;
mod panel_parts;
mod pointer;
mod state;
#[cfg(test)]
mod tests;
mod vm_dialogs;

use panel_parts::{
    ClockBlink, FundsFlash, HIDDEN, PerformanceBlink, Pressed, Shown, ShownHeadline, SignHook,
};
use pointer::FadingBalloon;
pub use state::{
    ARCHTOOL_DELETE, BLD_DRAG_DOWN, BLD_DRAG_UP, BUY_MONEYBACK, CLICK, DIALOG_FADE_DURATION_MS,
    DialogKey, ERROR, Hud, INTERFACE, LIMIT_MS, MONEYBACK, OBJECT_PLACE, OBJECT_ROTATE,
    OptionsDialog, PIE_APPEAR, PIE_HIGHLIGHT, PIE_SELECT, QUEUE_DELETE, QUEUED, TERRAIN_LEVEL,
    TERRAIN_LOWER, TERRAIN_RAISE, WHOOSH,
};
pub(crate) use state::{HudShared, HudStatic};
use state::{PortraitTip, PreparedNeedsPass, STATUS_BACK, STATUS_SIZE, STATUS_TEXT, tip_delay_us};
use vm_dialogs::CapturedNonModal;

/// The residential Buy Mode catalog with its popup rating, sell prompt and
/// category button labels, loaded on first use.
/// Whether the lot's upper level holds anything: a floor, a wall or an
/// object on one of its tiles inside the lot's size. The original works
/// this out with the rooms (`0x479d9a`: for each tile of level 2, the
/// tile's first object `0x432500`, its floor word, or its wall cell's
/// segment byte, `0x479efe..0x479f3e`) into the lot's byte `+0x80`
/// (read by `0x4cfab1`). Here it is read from the lot's arrays as they
/// are; it differs from the original's only for an object on the upper
/// level's tile grid with no floor or wall there, put since the rooms
/// were last worked out.
pub(crate) fn upper_level_holds_anything(world: &World) -> bool {
    const FULL: usize = 64;
    let size = usize::try_from(world.size).unwrap_or(0).min(FULL);
    // Of each array, how many bytes from a cell's start to test: the first
    // object's ID, the floor's pattern (one byte or two, as the lot holds
    // it), and the wall cell's segments.
    let arrays: Vec<(&sims_formats::lot::Array, usize)> = [
        (UPPER_GRID, 2),
        (sims_sim::load::FLOORS[1], 2),
        (sims_sim::load::WALLS[1], 1),
    ]
    .into_iter()
    .filter_map(|(id, len)| {
        let array = world.arrays.get(&id)?;
        Some((array, len.min(array.stride)))
    })
    .collect();
    (0..size).any(|x| {
        (0..size).any(|y| {
            let cell = x * FULL + y;
            arrays.iter().any(|&(array, len)| {
                // Checked: a malformed lot's stride reads as nothing there.
                cell.checked_mul(array.stride)
                    .and_then(|at| array.data.get(at..at.checked_add(len)?))
                    .is_some_and(|bytes| bytes.iter().any(|&b| b != 0))
            })
        })
    })
}

/// Whether `mode` can be entered on `world`, a lot that is `residential`
/// or not ([`sims_ui::hud::mode_enabled`], with global 32 = 1 as editing
/// and `!world.fires.is_empty()` as the `0x108`/`+0x64` emergency lock).
pub(crate) fn mode_enabled(mode: Mode, world: &World, residential: bool) -> bool {
    let edit_mode = world.globals.get(32).copied().unwrap_or(0) == 1;
    let emergency_active = !world.fires.is_empty();
    hud::mode_enabled(mode, residential, edit_mode, emergency_active)
}

/// The upper level's object grid ([`sims_sim::load::GROUND_GRID`]'s
/// counterpart): for each tile, the ID of the first object on it, or 0.
const UPPER_GRID: u16 = 103;

/// The upper level's tile flags, rebuilt by [`World::rebuild_rooms`]
/// (`0x479d9a`). Bit 1 marks a flat tile that could hold a floor: one
/// over an enclosed or covered ground tile, or one beside an upper floor
/// with enclosed (or, next to it, covered) ground near it.
const UPPER_FLAGS: u16 = 108;

/// The lot's byte `+0x81` (read only by `0x4cfabd`): the last room
/// rebuild marked some upper-level tile as supported (`0x47aedf`,
/// `0x47af54`). The rebuild clears the byte first and sets it with the
/// tile's bit 1, so it is exactly "some tile of the upper level's flags
/// has bit 1".
///
/// Only the tiles the rebuild's last pass visits count (`x` and `y` in
/// `1..size - 1`, as [`World::rebuild_rooms`] does): a bit elsewhere, or
/// in an array of the wrong shape, is nothing the rebuild set.
pub(crate) fn upper_level_supported(world: &World) -> bool {
    const FULL: usize = 64;
    // The rebuild's shape (`sims_sim::rooms`' array check): anything else
    // it refuses, so it set nothing there.
    let Some(array) = world.arrays.get(&UPPER_FLAGS).filter(|array| {
        array.width == FULL
            && array.height == FULL
            && array.stride == 1
            && array.data.len() == FULL * FULL
    }) else {
        return false;
    };
    let size = usize::try_from(world.size).unwrap_or(0).min(FULL);
    let inner = 1..size.saturating_sub(1);
    inner
        .clone()
        .any(|x| inner.clone().any(|y| array.data[x * FULL + y] & 1 != 0))
}

/// Whether the floor-up button is enabled (`0x53acaf..0x53ad0c`): when
/// the upper level holds anything ([`upper_level_holds_anything`], the
/// lot's byte `+0x80`), or, in Build mode only (the controller's `+8`
/// zero, `0x416920`), when anything on it is supported
/// ([`upper_level_supported`], byte `+0x81`).
pub(crate) fn floor_up_enabled(mode: Mode, world: &World) -> bool {
    upper_level_holds_anything(world) || (mode == Mode::Build && upper_level_supported(world))
}
