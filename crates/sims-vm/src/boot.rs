//! A house booted for play: the lot load run in the original's order, then
//! one tick at a time.
//!
//! [`Lot::load`] runs every load step (docs/roadmap.md, load sequence)
//! and leaves the lot as the original's first tick finds it, or as the
//! first step that is not ported left it ([`LoadReport::stopped`]).
//! [`Lot::step`] runs one lot update ([`Interpreter::lot_update`]) and
//! then the house view's frame when [`Frames`] draws one after it.
//! Between steps, [`Lot::world`] reads the state; nothing outside the
//! simulation writes it.
//!
//! `sims boot` prints what this does; presentation crates use it to
//! watch a lot run.

pub mod save;

use crate::play::Play;
use crate::selection::publish_waited_for;
use crate::{
    Answer, Answers, BuyCursor, BuyRefusal, Callback, CatalogSource, Interpreter, PanelMode,
    Player, Program, Shown, ShownSpecialPanel, SkippedFrame, SpecialPanelResponse, SpecialPanels,
    Stream, TickError, Update,
};
use sims_content::{
    Animations, ArchivePool, AvatarRegistry, Catalog, House, Index, Install, Neighborhood, People,
    Surfaces,
};
use sims_core::CrtRng;
use sims_sim::World;
use sims_sim::load::{Context, Household};
use sims_sim::motives::Tuning;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::sync::Arc;

mod build_mode;
mod buy_mode;
mod interactions;
mod loading;
mod lot_info;
mod modes;
mod state;
mod step;
#[cfg(test)]
mod tests;
mod types;

use lot_info::{EFFECT_SHOWN, SIGN, VIEW_LEVEL, read_lot_info};
pub(crate) use lot_info::{
    apply_handoff_skeletons, lot_zoning, read_default_character_name, read_simulator, residential,
};
pub use lot_info::{default_character_name, opening_rotation};
use step::keep_removed;
pub(crate) use types::{
    ActiveBuyCursor, DeferredOfflineSync, HistoryKind, NeighborhoodOrigin, Rollback,
};
pub use types::{
    AnswerError, Asking, AskingSpecialPanel, Cancelled, EventIconTrigger, Finished, FloorClick,
    Frames, Handoff, Highlight, LoadReport, Lot, Menu, OrderError, PeopleRefresh, PreloadedBoot,
    PreloadedPeople, SHOW_SITUATION_INFO_TREE, SpecialPanelAnswerError, StepError,
    load_ordered_wardrobe,
};
use types::{LotPlayer, Stop, alloc_buy_cursor_token};

/// Anything that stops a boot, with a message that says where.
pub type BootError = Box<dyn std::error::Error + Send + Sync>;

/// Whether an interactive tick keeps its snapshot the way it did before
/// [`Rollback`]: a whole world clone whose objects the tick copies as it
/// changes them. The tests run both ways side by side.
#[cfg(test)]
fn full_clone_rollback() -> bool {
    tests::FULL_CLONE_ROLLBACK.with(std::cell::Cell::get)
}

#[cfg(not(test))]
#[inline(always)]
const fn full_clone_rollback() -> bool {
    false
}
