//! Co-op multiplayer VM session bridge (`docs/vision.md`, "Multiplayer (v1)").
//!
//! Wires [`sims_net::SessionState`] and [`sims_net::Command`] batches into
//! [`crate::Interpreter`] and [`crate::boot::Lot`] while keeping single-player
//! execution (`coop == None`) 100% bit-for-bit identical:
//!
//! - **Global 3 (`Selected Person ID`) multiplayer policy:**
//!   - *"Am I the selected Sim?"*: when a Sim's own script reads Global 3 and
//!     **any** player in [`SessionState`] has that Sim selected, it resolves to
//!     that Sim's own ID.
//!   - *"Who is the player's Sim?"*: when a non-Sim or unselected activity
//!     script reads Global 3, it resolves to the most relevant player's selected
//!     Sim (the player whose command/party started the activity, or whose
//!     selected Sim is the stack object), falling back to the host's selected
//!     Sim.
//!   - Script-driven Global 3 writes (e.g. *Magic – Kid To Adult Backfire*)
//!     update the player(s) who had the affected Sim selected, falling back to
//!     the activity owner or host, and reconcile `world.selected()` immediately.
//! - **Per-player `camera_rotation` & isolated local camera panning:**
//!   - `Look Towards`, `Generic Sims Call 12` (tile depth), `Find Location`
//!     mode 5, and head model placement resolve the camera rotation of the
//!     player selecting `me` (for person scripts, strictly falling back to the
//!     host) or the player selecting `stack_object` / owning the activity (for
//!     non-person scripts).
//!   - Local camera panning (`Lot::view_centre`) NEVER feeds the co-op
//!     simulation; portrait search uses an authoritative lot-coordinate
//!     `portrait_anchor` (or tile-independent search when `None`).
//! - **Authoritative co-op `Frames` schedule & Tutorial/Help suppression:**
//!   - One authoritative [`Frames`] schedule is installed on attach, serialized
//!     in co-op snapshots, and hashed in [`Lot::coop_world_hash`].
//!   - Tutorial lots (`Global 26 != 0`) are refused on co-op attach, and
//!     Tutorial / Help System controllers (libraries using opcode 10 or 34) are
//!     deterministically parked so single-player help never pauses a co-op lot.
//! - **Sequential command execution, frozen dialog replay & atomic Buy/Build:**
//!   - Commands in a batch execute sequentially in exact host-stamped order,
//!     validating selections and dialog button statuses before mutating session
//!     state and enforcing mode gates at each command's position.
//!   - Interrupted ticks freeze their pre-tick `(session, activity_owners,
//!     free_will)` across all dialogs in the tick and through answered-but-paused
//!     snapshots, replaying identically on live peers and snapshot joiners.
//!   - `SimActionPick` resolves against a throwaway issuer-specific `pie_menu`
//!     probe and commits staged `world` + ownership only when queued/executed.
//!   - `BuyBuild` edits execute atomically on a staged `(World, CoopVmContext)`
//!     using catalog [`BuildPrices`], enforcing exact facing/container/style/
//!     pattern and purging all detached history before committing.

use crate::boot::save::{SaveError, Saved};
use crate::boot::{AnswerError, Frames, Lot, Menu, OrderError, SpecialPanelAnswerError, StepError};
use crate::build::{
    BuildPrices, FloorDragMode, SPLIT_FLOOR_ID, WALL_ASCENDING, WALL_DESCENDING, WALL_EAST,
    WALL_NORTH, WALL_SOUTH, WALL_WEST, WallDragMode, WallFace, WallStyle, WallpaperDragMode,
    is_buildable_tile, plan_floor_edit, plan_wall_drag_with_definitions, plan_wallpaper_edit,
};
use crate::buy::{BuyPurchase, snap_to_tile_centre};
use crate::dialog_non_modal::NonModalAnswerError;
use crate::interpreter::{Interpreter, Stream};
use crate::orders::MenuEntry;
use crate::{
    Answer, Answers, PanelMode, Shown, ShownSpecialPanel, SpecialPanelRequest,
    SpecialPanelResponse, Update,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sims_content::ui_graphics::US_ENGLISH;
use sims_content::{Install, Surfaces, atoi};
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;
use sims_net::{
    AppliedBatch, BuyBuildEdit, CameraRotation, Command, CommandIgnoreReason, CommandRejectReason,
    DialogAnswer, DialogId, InviteTicket, PlayerId, PlayerMode, PlayerRole, SessionError,
    SessionState, SimSpeed, StampedCommand, StateFingerprint, Tick, TickBatch,
};
use sims_sim::World;
use sims_sim::load::{ExpandedWall, WALLS};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

mod attach;
mod batch;
mod buy_build;
mod command;
mod context;
mod pick;
mod session;
mod snapshot;
#[cfg(test)]
mod tests;
mod wire;

pub(crate) use context::FrozenDialogTick;
pub use context::{
    CoopBatchReport, CoopCommandStatus, CoopError, CoopFork, CoopVmContext, NonModalPrompts,
};
// Only `session` calls it now; the re-export keeps its `crate::coop` path.
#[allow(unused_imports)]
pub(crate) use session::sync_session_globals;
use session::{
    apply_session_command, record_selection_deltas, resolve_cancel_uid, snapshot_selections,
    sync_pause_global,
};
use wire::default_build_prices_from_surfaces;
pub use wire::{
    build_prices_from_install, cancel_uid_to_wire, dialog_answer_to_special_panel_response,
    menu_entry_to_pick_command, player_mode_to_panel_mode, special_panel_answer_command,
    special_panel_response_to_dialog_answer,
};

/// Global 3: selected person ID (`0x445449`).
const GLOBAL_SELECTED: usize = 3;
/// Global 15: host simulation language.
const GLOBAL_LANGUAGE: usize = 15;
/// Global 17: simulation paused flag (`0x46d813`).
const GLOBAL_PAUSED: usize = 17;
/// Global 26: tutorial flag (`0x4878f3`, single-player only).
const GLOBAL_TUTORIAL: usize = 26;
/// Global 30: Free Will (`0x432220`).
pub(crate) const GLOBAL_FREE_WILL: usize = 30;
/// Global 33: Machine Level (fixed per session for determinism).
const GLOBAL_MACHINE_LEVEL: usize = 33;

/// Object data word 1: facing (`0..=7`).
const DATA_FACING: usize = 1;

/// Where an object off the lot is parked (`x`, `y`): the factory's and the
/// removal's tile (`crate::factory`, `crate::removal`).
const PARKED: [i32; 2] = [-16, -16];

/// SimAntics opcode 10 (`Tutorial` / `own_events`) and opcode 34 (`UI Effect`),
/// used exclusively by the single-player Tutorial and Help System controllers.
const OPCODE_TUTORIAL: u16 = 10;
const OPCODE_UI_EFFECT: u16 = 34;
/// Scheduler flag 1 (`READY`): cleared to park single-player Help System
/// controllers in co-op mode.
const SCHEDULER_READY: u16 = 1;

/// Domain separator for [`Lot::coop_world_hash`].
const COOP_WORLD_HASH_DOMAIN: &[u8] = b"sims-vm/coop-world/v1\0";
/// Magic prefix distinguishing a `snapshot::CoopSnapshotEnvelope` from raw
/// [`Saved`] bytes.
const COOP_SNAPSHOT_MAGIC: &[u8; 4] = b"SCOP";
/// Wire version of `snapshot::CoopSnapshotEnvelope`.
const COOP_SNAPSHOT_VERSION: u32 = 3;

/// Tagged `DialogAnswer::status` values carrying [`SpecialPanelResponse`] over
/// [`Command::AnswerBlockingDialog`] (disjoint from ordinary statuses `2..=4`).
const SPECIAL_PANEL_STATUS_LOT_CANCEL: u8 = 0x81;
const SPECIAL_PANEL_STATUS_LOT_PICK: u8 = 0x82;
const SPECIAL_PANEL_STATUS_NEIGHBOR_CANCEL: u8 = 0x83;
const SPECIAL_PANEL_STATUS_NEIGHBOR_PICK: u8 = 0x84;
const SPECIAL_PANEL_STATUS_SELECTION_CANCEL: u8 = 0x85;
const SPECIAL_PANEL_STATUS_SELECTION_ACCEPT: u8 = 0x86;
const SPECIAL_PANEL_STATUS_DISMISSED: u8 = 0x87;
