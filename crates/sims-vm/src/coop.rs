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
    is_buildable_tile, plan_floor_edit, plan_wall_drag_with_catalog, plan_wallpaper_edit,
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
/// Magic prefix distinguishing [`CoopSnapshotEnvelope`] from raw [`Saved`] bytes.
const COOP_SNAPSHOT_MAGIC: &[u8; 4] = b"SCOP";
/// Wire version of [`CoopSnapshotEnvelope`].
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

/// Encodes a [`SpecialPanelResponse`] into a [`DialogAnswer`] suitable for
/// lockstep [`Command::AnswerBlockingDialog`].
#[must_use]
pub fn special_panel_response_to_dialog_answer(response: &SpecialPanelResponse) -> DialogAnswer {
    match *response {
        SpecialPanelResponse::Lot(None) => DialogAnswer {
            status: SPECIAL_PANEL_STATUS_LOT_CANCEL,
            bitmap_id: None,
            text: None,
        },
        SpecialPanelResponse::Lot(Some(lot)) => DialogAnswer {
            status: SPECIAL_PANEL_STATUS_LOT_PICK,
            bitmap_id: Some(lot),
            text: None,
        },
        SpecialPanelResponse::Neighbor(None) => DialogAnswer {
            status: SPECIAL_PANEL_STATUS_NEIGHBOR_CANCEL,
            bitmap_id: None,
            text: None,
        },
        SpecialPanelResponse::Neighbor(Some(neighbor)) => DialogAnswer {
            status: SPECIAL_PANEL_STATUS_NEIGHBOR_PICK,
            bitmap_id: Some(neighbor),
            text: None,
        },
        SpecialPanelResponse::Selection {
            accepted: false,
            index,
        } => DialogAnswer {
            status: SPECIAL_PANEL_STATUS_SELECTION_CANCEL,
            bitmap_id: Some(index),
            text: None,
        },
        SpecialPanelResponse::Selection {
            accepted: true,
            index,
        } => DialogAnswer {
            status: SPECIAL_PANEL_STATUS_SELECTION_ACCEPT,
            bitmap_id: Some(index),
            text: None,
        },
        SpecialPanelResponse::Dismissed => DialogAnswer {
            status: SPECIAL_PANEL_STATUS_DISMISSED,
            bitmap_id: None,
            text: None,
        },
    }
}

/// Decodes a [`DialogAnswer`] produced by [`special_panel_response_to_dialog_answer`]
/// back into a typed [`SpecialPanelResponse`].
pub fn dialog_answer_to_special_panel_response(
    answer: &DialogAnswer,
) -> Result<SpecialPanelResponse, String> {
    if answer.text.is_some() {
        return Err("special panel response must not carry text payload".into());
    }
    match (answer.status, answer.bitmap_id) {
        (SPECIAL_PANEL_STATUS_LOT_CANCEL, None) => Ok(SpecialPanelResponse::Lot(None)),
        (SPECIAL_PANEL_STATUS_LOT_PICK, Some(lot)) => Ok(SpecialPanelResponse::Lot(Some(lot))),
        (SPECIAL_PANEL_STATUS_NEIGHBOR_CANCEL, None) => Ok(SpecialPanelResponse::Neighbor(None)),
        (SPECIAL_PANEL_STATUS_NEIGHBOR_PICK, Some(neighbor)) => {
            Ok(SpecialPanelResponse::Neighbor(Some(neighbor)))
        }
        (SPECIAL_PANEL_STATUS_SELECTION_CANCEL, Some(index)) => {
            Ok(SpecialPanelResponse::Selection {
                accepted: false,
                index,
            })
        }
        (SPECIAL_PANEL_STATUS_SELECTION_ACCEPT, Some(index)) => {
            Ok(SpecialPanelResponse::Selection {
                accepted: true,
                index,
            })
        }
        (SPECIAL_PANEL_STATUS_DISMISSED, None) => Ok(SpecialPanelResponse::Dismissed),
        (status, bitmap_id) => Err(format!(
            "invalid special panel dialog answer (status={status:#x}, bitmap_id={bitmap_id:?})"
        )),
    }
}

/// Builds a lockstep [`Command::AnswerBlockingDialog`] answering an active
/// co-op special panel (`CoopBatchReport::opened_special_panel`).
#[must_use]
pub fn special_panel_answer_command(
    dialog_id: DialogId,
    response: &SpecialPanelResponse,
) -> Command {
    Command::AnswerBlockingDialog {
        dialog_id,
        answer: special_panel_response_to_dialog_answer(response),
    }
}

/// `GameData/Build.iff` `STR#` chunk IDs (`0x4cd453`, `0x4cd696`, `0x4cd71b`).
const STR_WALLS: u16 = 129;
const STR_FLOORS: u16 = 130;
const STR_WALLPAPERS: u16 = 131;
const STR_PLUGIN_FLOOR: u16 = 134;
const STR_PLUGIN_WALL: u16 = 135;

/// Built-in wall/fence style table matching `cWinArch` (`0x4cd464..0x4cd608`):
/// `(style_id, str_entry_1based, default_price)`.
const BUILTIN_WALL_STYLES: [(u16, usize, i32); 5] = [
    (1, 1, 70),
    (2, 2, 10),
    (12, 4, 35),
    (13, 3, 45),
    (14, 5, 45),
];

/// Maps [`sims_net::PlayerMode`] onto the simulator's [`PanelMode`].
///
/// Note: in `Sims.exe` 1.91, `0x4cea5d` uses UI panel enum values (`Build = 0`,
/// `Buy = 1`, `Live = 2`), whereas `0x4ce44f` writes Global 19 as `0` Live,
/// `1` Build, `2` Buy (`crate::buy::panel_mode`, `tick.rs:574`, `pick.rs:89`).
/// Mapping through [`PanelMode`] guarantees Global 19 uses the exact simulator
/// encoding.
pub const fn player_mode_to_panel_mode(mode: PlayerMode) -> PanelMode {
    match mode {
        PlayerMode::Live => PanelMode::Live,
        PlayerMode::Build => PanelMode::Build,
        PlayerMode::Buy => PanelMode::Buy,
    }
}

/// Converts a [`MenuEntry`] listed by [`Lot::coop_pie_menu`] into the exact
/// lockstep [`Command::SimActionPick`] payload (preserving dynamic arguments
/// and join actions).
pub fn menu_entry_to_pick_command(entry: &MenuEntry) -> Command {
    Command::SimActionPick {
        sim_id: entry.action.caller as u16,
        target_id: entry.action.target as u16,
        menu_index: entry.action.table_index as i16,
        joining: entry.action.join != 0,
        args: entry.action.args,
    }
}

/// Encodes a 32-bit interaction UID returned by [`CoopCommandStatus::QueuedInteraction`]
/// into the `i16` wire field of [`Command::SimActionCancel`].
///
/// [`Lot::apply_coop_batch`] resolves the wire `i16` back to the exact `i32`
/// UID on the target Sim's active/queued interaction list (at most 9 entries),
/// supporting serials beyond `32767` cleanly while deterministically refusing
/// any ambiguous 16-bit wrap collision.
pub const fn cancel_uid_to_wire(uid: i32) -> i16 {
    uid as i16
}

/// Builds the full catalog [`BuildPrices`] table (wall style overrides,
/// built-in floors/wallpapers from `GameData/Build.iff`, and plug-in
/// `.flr`/`.wll` prices from `surfaces`) matching `cArchCatalog`
/// (`0x4cd149..0x4cd9a5`).
pub fn build_prices_from_install(install: &Install, surfaces: &Surfaces) -> BuildPrices {
    let build_iff = install
        .file("GameData/Build.iff")
        .ok()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| Iff::parse(bytes).ok());

    let str_price = |chunk_id: u16, entry_1based: usize| -> Option<i32> {
        let iff = build_iff.as_ref()?;
        let chunk = iff.get(b"STR#", chunk_id)?;
        let table = StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk)).ok()?;
        let base = entry_1based.checked_sub(1)? * 3;
        let name = table.entry(base, US_ENGLISH)?.text.as_str();
        if name.is_empty() {
            return None;
        }
        let price_entry = table.entry(base + 1, US_ENGLISH)?;
        Some(atoi(&price_entry.raw_text))
    };

    let mut prices = BuildPrices::default();

    // 1. Wall & fence styles (`STR# 129`).
    for (style_id, entry_1based, fallback_price) in BUILTIN_WALL_STYLES {
        let price = str_price(STR_WALLS, entry_1based).unwrap_or(fallback_price);
        prices.styles.insert(style_id, price);
    }
    let std_price = prices.styles.get(&1).copied().unwrap_or(70);
    prices.styles.insert(22, std_price);
    prices.styles.insert(23, std_price);

    // 2. Built-in & plug-in floors (`STR# 130` & `STR# 134`).
    let def_floor_price = str_price(STR_PLUGIN_FLOOR, 1).unwrap_or(20);
    for key in 1u16..=29 {
        if (9..=13).contains(&key) {
            continue;
        }
        if let Some(price) = str_price(STR_FLOORS, usize::from(key)) {
            prices.floors.insert(key, price);
        }
    }
    for file in &surfaces.floors.files {
        let price = file.price.unwrap_or(def_floor_price);
        for &key in file.keys.values() {
            prices.floors.insert(key, price);
        }
    }

    // 3. Built-in & plug-in wallpapers (`STR# 131` & `STR# 135`).
    let def_wall_price = str_price(STR_PLUGIN_WALL, 1).unwrap_or(5);
    for key in 1u16..=30 {
        if let Some(price) = str_price(STR_WALLPAPERS, usize::from(key)) {
            prices.walls.insert(key, price);
        }
    }
    for file in &surfaces.walls.files {
        let price = file.price.unwrap_or(def_wall_price);
        for &key in file.keys.values() {
            if (248..=255).contains(&key) {
                continue;
            }
            prices.walls.insert(key, price);
        }
    }

    prices
}

/// Builds a fallback [`BuildPrices`] from `surfaces` alone when no `Install`
/// handle is available (e.g. synthetic unit tests or default attach).
fn default_build_prices_from_surfaces(surfaces: &Surfaces) -> BuildPrices {
    let mut prices = BuildPrices::default();
    for (style_id, _, fallback_price) in BUILTIN_WALL_STYLES {
        prices.styles.insert(style_id, fallback_price);
    }
    prices.styles.insert(22, 70);
    prices.styles.insert(23, 70);
    for file in &surfaces.floors.files {
        let price = file.price.unwrap_or(20);
        for &key in file.keys.values() {
            prices.floors.insert(key, price);
        }
    }
    for file in &surfaces.walls.files {
        let price = file.price.unwrap_or(5);
        for &key in file.keys.values() {
            if (248..=255).contains(&key) {
                continue;
            }
            prices.walls.insert(key, price);
        }
    }
    prices
}

/// Complete frozen pre-tick co-op inputs preserved across every blocking modal
/// dialog in an interrupted tick (and through answered-but-paused states and
/// snapshots) so live replay and snapshot restore always execute the exact
/// same interrupted tick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FrozenDialogTick {
    pub session: SessionState,
    pub activity_owners: BTreeMap<u16, PlayerId>,
    pub free_will: bool,
    /// Players who issued an accepted `Command::SelectPerson` while this
    /// interrupted tick remained frozen; post-replay merge never overwrites
    /// their explicit choice even if they reselected the original Sim.
    pub intervening_selections: BTreeSet<PlayerId>,
}

impl FrozenDialogTick {
    fn digest(&self) -> [u8; 32] {
        #[derive(Serialize)]
        struct Canonical<'a> {
            session_fp: StateFingerprint,
            activity_owners: &'a BTreeMap<u16, PlayerId>,
            free_will: bool,
            intervening_selections: &'a BTreeSet<PlayerId>,
        }
        let body = postcard::to_allocvec(&Canonical {
            session_fp: self.session.session_fingerprint(),
            activity_owners: &self.activity_owners,
            free_will: self.free_will,
            intervening_selections: &self.intervening_selections,
        })
        .expect("FrozenDialogTick postcard serialization is infallible");
        let mut h = Sha256::new();
        h.update(b"sims-vm/coop-frozen-dialog/v2\0");
        h.update(&body);
        h.finalize().into()
    }
}

/// A warm fork of a co-op lot ([`Lot::fork_coop`]), which only
/// [`Lot::restore_coop_fork`] takes: the lot's in-memory save and its
/// co-op context, taken together when the lot could be forked.
#[derive(Clone)]
pub struct CoopFork {
    saved: Saved,
    ctx: CoopVmContext,
}

/// Co-op multiplayer context attached to a [`Lot`] / [`Interpreter`].
///
/// Always `None` in single-player so single-player execution stays 100%
/// bit-for-bit identical.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoopVmContext {
    /// Deterministic shared co-op session state.
    pub session: SessionState,
    /// Maps an object/Sim ID to the player whose command most recently started
    /// an activity involving it (used to answer *"Who is the player's Sim?"*
    /// for Global 3 and per-player camera rotation on non-Sim activity scripts).
    pub activity_owners: BTreeMap<u16, PlayerId>,
    /// Next deterministic blocking modal [`DialogId`] to allocate.
    pub next_dialog_id: u64,
    /// Currently open blocking modal dialog awaiting first-answer-wins, if any.
    pub active_dialog: Option<DialogId>,
    /// Currently open blocking special panel (`Dialog` kinds `5..=15`) awaiting
    /// first-answer-wins, if any.
    pub active_special_panel: Option<(DialogId, ShownSpecialPanel)>,
    /// Frozen pre-tick inputs for an interrupted dialog tick (preserved across
    /// every dialog in the tick and through answered-but-paused states until
    /// replay completes).
    pub(crate) frozen_dialog: Option<FrozenDialogTick>,
    /// Deferred `Command::SetSpeed` received while a blocking dialog froze
    /// `self.world`, applied as soon as the dialog replay completes.
    pub(crate) pending_speed_sync: bool,
    /// Authoritative co-op frame draw schedule installed on every peer so
    /// animator/room/outfit side effects of drawing never diverge after resync.
    pub frames: Frames,
    /// Optional authoritative lot-coordinate tile `[tx, ty]` used as the
    /// portrait search start in co-op mode (never influenced by local camera
    /// panning or per-player rotation). `None` uses tile-independent search.
    pub portrait_anchor: Option<[i8; 2]>,
    /// Shared Architecture pricing table used for co-op Build Mode edits.
    pub build_prices: BuildPrices,
    /// Whether [`Lot::apply_coop_batch`] steps in play mode (`Lot::step_play`)
    /// instead of strict mode (`Lot::step`). Defaults to `false`.
    pub play_mode: bool,
    /// Temporary per-player override active only during throwaway local checks
    /// (such as [`Lot::coop_pie_menu`]) so check trees see that exact player's
    /// selected Sim and camera rotation.
    pub(crate) active_player_override: Option<PlayerId>,
    /// The identity of each dialog that does not stop the game shown now
    /// ([`NonModalPrompts`]).
    pub non_modal_prompts: NonModalPrompts,
    /// Every object deleted since [`Lot::apply_coop_batch`] last took them,
    /// in deletion order ([`CoopVmContext::remove_object`]). The batch
    /// moves the ones its commands and its mode change deleted to the
    /// lot's [`Lot::take_removed`], before it steps, and drops the step's,
    /// whose `0x87` reaches the UI through [`Update::ui_effects`]. It is not
    /// hashed.
    pub(crate) removals: Vec<u16>,
}

/// The identity of each dialog that does not stop the game shown in co-op,
/// one per prompt, which [`Command::AnswerNonModalPrompt`] names.
///
/// A choice is shown again every tick its caller runs, each time as a new
/// record with the same operands, so neither the record nor its operands
/// tell one prompt from the same prompt asked again after an answer. The
/// table is shared simulation state: after every completed tick (and when
/// co-op attaches) each caller's first shown record keeps its prompt if it
/// still has the operands the prompt was for, or takes the next one; an
/// applied answer ends its caller's prompt, so a record shown after it,
/// even with the same operands, is a new prompt that a late answer does
/// not reach. Every peer applies the same batches to the same records, so
/// every peer numbers them alike; the table is in the co-op fingerprint
/// and the co-op snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NonModalPrompts {
    /// The last prompt given (0 before the first).
    last: u64,
    /// Each caller's shown prompt: the operands it was for and its number.
    shown: BTreeMap<u16, ([u8; 8], u64)>,
}

impl NonModalPrompts {
    /// The prompt `caller` shows, if it still shows `operands`.
    pub fn prompt(&self, caller: u16, operands: [u8; 8]) -> Option<u64> {
        self.shown
            .get(&caller)
            .filter(|(shown, _)| *shown == operands)
            .map(|&(_, prompt)| prompt)
    }

    /// Brings the table up to `shown` (the records shown now, in the
    /// registry's order).
    fn sync(&mut self, shown: &[crate::NonModalDialog]) {
        let mut next = BTreeMap::new();
        for dialog in shown {
            if next.contains_key(&dialog.caller) {
                continue;
            }
            let prompt = match self.shown.get(&dialog.caller) {
                Some(&(operands, prompt)) if operands == dialog.operands => prompt,
                _ => {
                    self.last = self.last.saturating_add(1);
                    self.last
                }
            };
            next.insert(dialog.caller, (dialog.operands, prompt));
        }
        self.shown = next;
    }

    /// Ends `caller`'s prompt: it was answered.
    fn answered(&mut self, caller: u16) {
        self.shown.remove(&caller);
    }
}

impl CoopVmContext {
    /// Creates a new co-op VM context wrapping `session` with the authoritative
    /// default [`Frames`] schedule.
    pub fn new(session: SessionState) -> Self {
        Self {
            session,
            activity_owners: BTreeMap::new(),
            next_dialog_id: 1,
            active_dialog: None,
            active_special_panel: None,
            frozen_dialog: None,
            pending_speed_sync: false,
            frames: Frames::default(),
            portrait_anchor: None,
            build_prices: BuildPrices::default(),
            play_mode: false,
            active_player_override: None,
            non_modal_prompts: NonModalPrompts::default(),
            removals: Vec::new(),
        }
    }

    /// Configures whether [`Lot::apply_coop_batch`] runs in play mode.
    pub fn with_play_mode(mut self, play_mode: bool) -> Self {
        self.play_mode = play_mode;
        self
    }

    /// Sets the authoritative co-op [`Frames`] draw schedule.
    pub fn with_frames(mut self, frames: Frames) -> Self {
        self.frames = frames;
        self
    }

    /// Sets the authoritative lot-coordinate portrait search anchor `[tx, ty]`.
    pub fn with_portrait_anchor(mut self, anchor: Option<[i8; 2]>) -> Self {
        self.portrait_anchor = anchor;
        self
    }

    /// Sets the authoritative catalog [`BuildPrices`] table for co-op Build
    /// Mode edits (e.g. from [`build_prices_from_install`]).
    pub fn with_build_prices(mut self, prices: BuildPrices) -> Self {
        self.build_prices = prices;
        self
    }

    /// Records that `player` initiated an activity on `object_id`.
    pub fn record_activity_owner(&mut self, object_id: u16, player: PlayerId) {
        if object_id != 0 {
            self.activity_owners.insert(object_id, player);
        }
    }

    /// Removes a deleted object/Sim from `activity_owners` and clears any
    /// player selection pointing to it.
    pub fn remove_object(&mut self, id: u16) {
        self.removals.push(id);
        self.activity_owners.remove(&id);
        self.session.apply_script_selection_change(id, None);
    }

    /// Returns all unique Sim IDs currently selected by any player, in
    /// deterministic ascending order.
    pub fn selected_sims(&self) -> Vec<u16> {
        let mut sims = BTreeSet::new();
        for player in self.session.players.values() {
            if let Some(sim) = player.selected_sim {
                sims.insert(sim);
            }
        }
        sims.into_iter().collect()
    }

    /// Resolves a script read of Global 3 (`Selected Person ID`) according to
    /// `docs/vision.md` lines 155–168:
    ///
    /// 1. During a throwaway per-player check (`active_player_override`),
    ///    returns that player's selected Sim.
    /// 2. *"Am I the selected Sim?"*: when a Sim's own script (`me` is a
    ///    person) reads Global 3 and **any** player has `me` selected, returns
    ///    `me` so every player's Sim behaves identically to a selected Sim.
    /// 3. *"Who is the player's Sim?"*: otherwise resolves the most relevant
    ///    player's selected Sim — the player whose command started an activity
    ///    on `me`, then `stack_object`, then whichever player currently selects
    ///    `stack_object`, falling back to the host's selected Sim.
    pub fn resolve_global_3(&self, world: &World, me: u16, stack_object: i16) -> i16 {
        if let Some(player_id) = self.active_player_override {
            return self
                .session
                .players
                .get(&player_id)
                .and_then(|p| p.selected_sim)
                .map_or(0, |id| id as i16);
        }

        let me_is_person = world.objects.get(&me).is_some_and(|o| o.person.is_some());
        if me_is_person && self.session.is_sim_selected_by_any(me) {
            return me as i16;
        }

        let stack_u16 = u16::try_from(stack_object).ok().filter(|&id| id != 0);
        let actor_player = self
            .activity_owners
            .get(&me)
            .copied()
            .or_else(|| stack_u16.and_then(|id| self.activity_owners.get(&id).copied()))
            .or_else(|| {
                stack_u16.and_then(|id| {
                    self.session
                        .players
                        .values()
                        .find(|p| p.selected_sim == Some(id))
                        .map(|p| p.player_id)
                })
            });

        self.session
            .selected_sim_for_activity(actor_player)
            .map_or(0, |id| id as i16)
    }

    /// Applies a script-driven write to Global 3 (`docs/vision.md` lines
    /// 169–171, e.g. *Magic – Kid To Adult Backfire*).
    ///
    /// Updates every player who currently had the affected Sim selected
    /// (preferring `me` if it is a person, then `stack_object` if it is a
    /// person), falling back to the activity owner and finally the host.
    /// Returns the list of affected [`PlayerId`]s.
    pub fn write_global_3(
        &mut self,
        world: &World,
        me: u16,
        stack_object: i16,
        value: i16,
    ) -> Vec<PlayerId> {
        let new_sim = u16::try_from(value)
            .ok()
            .filter(|&id| id != 0 && world.objects.get(&id).is_some_and(|o| o.person.is_some()));
        if let Some(player_id) = self.active_player_override {
            if let Some(player) = self.session.players.get_mut(&player_id) {
                player.selected_sim = new_sim;
                return vec![player_id];
            }
            return Vec::new();
        }

        let me_is_person = world.objects.get(&me).is_some_and(|o| o.person.is_some());
        let stack_u16 = u16::try_from(stack_object).ok().filter(|&id| id != 0);
        let stack_is_person = stack_u16
            .and_then(|id| world.objects.get(&id))
            .is_some_and(|o| o.person.is_some());

        if me_is_person {
            let updated = self.session.apply_script_selection_change(me, new_sim);
            if !updated.is_empty() {
                return updated;
            }
        }
        if stack_is_person && let Some(target_sim) = stack_u16 {
            let updated = self
                .session
                .apply_script_selection_change(target_sim, new_sim);
            if !updated.is_empty() {
                return updated;
            }
        }
        if let Some(owner) = self
            .activity_owners
            .get(&me)
            .copied()
            .or_else(|| stack_u16.and_then(|id| self.activity_owners.get(&id).copied()))
            && let Some(player) = self.session.players.get_mut(&owner)
        {
            player.selected_sim = new_sim;
            return vec![owner];
        }
        let host = self.session.host_id;
        if let Some(player) = self.session.players.get_mut(&host) {
            player.selected_sim = new_sim;
            return vec![host];
        }
        Vec::new()
    }

    /// Resolves per-player `camera_rotation` (`0..=3`) for a script or
    /// simulation query on behalf of `me` (`docs/vision.md` lines 130–134).
    ///
    /// - For a **person** (`me` is a Sim): strictly resolves via
    ///   [`SessionState::camera_rotation_for_sim`], using the rotation of the
    ///   player selecting `me` (lowest [`PlayerId`] tie-breaker) and falling
    ///   back directly to the host's rotation if `me` is unselected.
    /// - For a **non-person** script: resolves via the player selecting
    ///   `stack_object` or owning the activity on `me`/`stack_object`, falling
    ///   back to the host's rotation.
    pub fn resolve_camera_rotation(&self, world: &World, me: u16, stack_object: Option<i16>) -> u8 {
        if let Some(player_id) = self.active_player_override {
            if let Some(player) = self.session.players.get(&player_id) {
                return player.camera_rotation.quarter_turns();
            }
            return self.host_camera_rotation();
        }

        if world.objects.get(&me).is_some_and(|o| o.person.is_some()) {
            return self.session.camera_rotation_for_sim(me).quarter_turns();
        }

        let stack_u16 = stack_object
            .and_then(|id| u16::try_from(id).ok())
            .filter(|&id| id != 0);
        if let Some(stack_id) = stack_u16
            && world
                .objects
                .get(&stack_id)
                .is_some_and(|o| o.person.is_some())
            && self.session.is_sim_selected_by_any(stack_id)
        {
            return self
                .session
                .camera_rotation_for_sim(stack_id)
                .quarter_turns();
        }

        if let Some(owner) = self
            .activity_owners
            .get(&me)
            .copied()
            .or_else(|| stack_u16.and_then(|id| self.activity_owners.get(&id).copied()))
            && let Some(player) = self.session.players.get(&owner)
        {
            return player.camera_rotation.quarter_turns();
        }

        self.host_camera_rotation()
    }

    /// Returns the host's normalized camera rotation (`0..=3`).
    pub fn host_camera_rotation(&self) -> u8 {
        self.session
            .players
            .get(&self.session.host_id)
            .map(|p| p.camera_rotation.quarter_turns())
            .unwrap_or(0)
    }
}

/// Execution outcome of a single stamped command inside [`Lot::apply_coop_batch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoopCommandStatus {
    /// Command executed cleanly against session/lot state.
    Applied,
    /// `SimActionPick` queued an interaction (or queue was full / at-once
    /// declined -> `None`).
    QueuedInteraction { uid: Option<i32> },
    /// `SimActionCancel` executed (`counted` indicates whether an action matched).
    CancelledInteraction { counted: bool },
    /// Winning `AnswerBlockingDialog` answered the active modal dialog.
    DialogAnswered {
        dialog_id: DialogId,
        winner: PlayerId,
    },
    /// Buy or Build edit committed cleanly.
    BuyBuildApplied,
    /// Rejected deterministically by [`SessionState`] policy (e.g. host lock).
    RejectedBySession(CommandRejectReason),
    /// Ignored deterministically by [`SessionState`] (e.g. losing dialog race).
    IgnoredBySession(CommandIgnoreReason),
    /// Gameplay command could not execute while a blocking modal dialog awaits
    /// answer or replay.
    IgnoredWhileDialogPending,
    /// Command was refused cleanly by the lot without halting the session.
    Refused(String),
}

/// Result of executing one authoritative lockstep batch on a [`Lot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoopBatchReport {
    /// Lockstep tick number executed.
    pub tick: Tick,
    /// Whether the lot actually stepped a simulation tick (`false` while
    /// paused or waiting on an unanswered blocking dialog).
    pub stepped: bool,
    /// Lot update details when `stepped` is `true` and no blocking dialog
    /// interrupted the tick.
    pub update: Option<Update>,
    /// Newly opened blocking modal dialog if stepping hit an unanswered dialog.
    pub opened_dialog: Option<(DialogId, Shown)>,
    /// Newly opened blocking special panel (`Dialog` kinds `5..=15`) if stepping
    /// hit an unanswered special panel.
    pub opened_special_panel: Option<(DialogId, ShownSpecialPanel)>,
    /// Per-command deterministic outcomes in exact batch sequence order.
    pub command_results: Vec<(StampedCommand, CoopCommandStatus)>,
    /// Any player selections altered by scripts (including immediate at-once /
    /// cancel callbacks and end-of-update reselection) during this batch.
    pub script_selection_changes: Vec<(PlayerId, Option<u16>)>,
    /// Sound requests emitted by synchronous lockstep commands (such as
    /// [`Command::TriggerEventOwnerIcon`]) before the tick step.
    pub command_sounds: Vec<crate::SoundEvent>,
    /// UI Effect requests emitted by synchronous lockstep commands before the
    /// tick step.
    pub command_ui_effects: Vec<crate::UiEffectEvent>,
    /// Cutaway/light mask rebuild bitmask from synchronous lockstep commands.
    pub command_masks_rebuilt: u8,
    /// Callers whose informing non-modal dialogs were promoted to `SHOWN` by a
    /// synchronous lockstep command (such as [`Command::TriggerEventOwnerIcon`]).
    pub command_non_modal_shown: Vec<u16>,
    /// Deterministic VM world hash after this batch (pass to
    /// `LockstepNode::report_local_tick`).
    pub world_hash: [u8; 32],
    /// Combined [`StateFingerprint`] matching `session.combined_fingerprint(world_hash)`.
    pub state_fingerprint: StateFingerprint,
}

/// Error returned by co-op batch execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoopError {
    /// [`Lot::attach_coop`] has not been called on this lot.
    NotAttached,
    /// Lockstep [`SessionState::apply_batch`] or continuity validation rejected
    /// the batch.
    Session(SessionError),
    /// Simulation tick failed fatally.
    Step(StepError),
    /// Lot was not ready to attach or execute co-op commands.
    Order(OrderError),
}

impl fmt::Display for CoopError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAttached => f.write_str("co-op VM context is not attached to this lot"),
            Self::Session(e) => write!(f, "co-op session error: {e}"),
            Self::Step(e) => write!(f, "co-op step error: {e}"),
            Self::Order(e) => write!(f, "co-op order error: {e}"),
        }
    }
}

impl std::error::Error for CoopError {}

impl From<SessionError> for CoopError {
    fn from(e: SessionError) -> Self {
        Self::Session(e)
    }
}

impl From<StepError> for CoopError {
    fn from(e: StepError) -> Self {
        Self::Step(e)
    }
}

impl From<OrderError> for CoopError {
    fn from(e: OrderError) -> Self {
        Self::Order(e)
    }
}

/// Auxiliary co-op VM metadata bundled with [`Saved`] bytes in
/// [`Lot::coop_snapshot_bytes`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct CoopSnapshotMeta {
    activity_owners: BTreeMap<u16, PlayerId>,
    next_dialog_id: u64,
    active_dialog: Option<DialogId>,
    active_special_panel: Option<(DialogId, ShownSpecialPanel)>,
    frozen_dialog: Option<FrozenDialogTick>,
    pending_speed_sync: bool,
    frames: Frames,
    portrait_anchor: Option<[i8; 2]>,
    build_prices: BuildPrices,
    play_mode: bool,
}

/// Canonical snapshot payload transmitted inside `SnapshotEnvelope::redb_bytes`
/// for mid-game join and drift recovery.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CoopSnapshotEnvelope {
    saved_bytes: Vec<u8>,
    meta: CoopSnapshotMeta,
}

/// Canonical subset of format-8 unencoded `World` fields plus `Lot`/co-op
/// continuation inputs hashed into [`Lot::coop_world_hash`].
///
/// **A change to these fields bumps `sims_net::PROTOCOL_VERSION`**: peers
/// on two builds would otherwise pass the handshake and then fail every
/// fingerprint check, even on an idle lot.
#[derive(Serialize)]
struct CoopWorldFingerprintTail<'a> {
    world_hash: [u8; 32],
    ticks: u32,
    view_rotation: u8,
    answered: bool,
    asking: Option<(u32, u16)>,
    asking_special_panel: Option<(u32, &'a SpecialPanelRequest)>,
    special_panels: &'a crate::SpecialPanels,
    special_panel_responses: &'a std::collections::VecDeque<crate::SpecialPanelResponse>,
    answers: &'a Answers,
    replay_view_rotation: Option<u8>,
    frames: &'a Frames,
    portrait_anchor: Option<[i8; 2]>,
    build_prices: Option<&'a BuildPrices>,
    play_mode: bool,
    play_fresh: &'a BTreeSet<u16>,
    last_dialog_text: &'a str,
    character_names: &'a BTreeMap<u32, String>,
    generated_portrait_2002: &'a BTreeSet<sims_sim::PortraitFile>,
    made_portrait_head: &'a BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: &'a BTreeSet<u32>,
    loaded_indexed_skeletons: &'a sims_sim::CowBox<BTreeMap<String, Option<String>>>,
    loaded_indexed_suits: &'a sims_sim::CowBox<BTreeMap<String, Option<bool>>>,
    loaded_indexed_suit_bones: &'a sims_sim::CowBox<BTreeMap<String, Vec<Vec<String>>>>,
    made_outfits: &'a sims_sim::CowBox<BTreeMap<u32, BTreeMap<usize, String>>>,
    person_outfits: &'a sims_sim::CowMap<u16, sims_sim::PersonOutfit>,
    scratch_ptr_set: sims_sim::ScratchPtrBitSerialize<'a>,
    scratch_ptr_set_to_next: sims_sim::ScratchPtrBitSerialize<'a>,
    scratch_ptr_expression: sims_sim::ScratchPtrBitSerialize<'a>,
    scratch_ptr_arg_slot: sims_sim::ScratchPtrBitSerialize<'a>,
    runtime_added_suits: &'a Vec<String>,
    suit_scan_cache: &'a Option<sims_sim::CowBox<Vec<String>>>,
    family_flags: &'a BTreeMap<i32, u32>,
    activity_owners: Option<&'a BTreeMap<u16, PlayerId>>,
    next_dialog_id: Option<u64>,
    active_dialog: Option<DialogId>,
    active_special_panel: Option<(DialogId, &'a ShownSpecialPanel)>,
    frozen_dialog_digest: Option<[u8; 32]>,
    pending_speed_sync: bool,
    /// The people the next draw refreshes the indicators of: the lot
    /// snapshot carries them (`Saved` format 11).
    indicator_queues: &'a sims_sim::IndicatorQueues,
    /// The length the registry's table of objects keeps past its highest
    /// object (`World::highest_freed`): the lot snapshot carries it
    /// (`Saved` format 13).
    highest_freed: u16,
    /// The text of each text-entry dialog answered and not yet read by its
    /// caller (`sims_sim::Dialogs::texts`): the lot snapshot carries it
    /// (`Saved` format 14).
    dialog_texts: BTreeMap<u16, Vec<String>>,
    /// The non-modal prompt table ([`NonModalPrompts`]).
    non_modal_prompts: Option<&'a NonModalPrompts>,
    /// Live outfit attachment order & winning catalog metadata and
    /// runtime-loaded `.ndx` suit catalog locations (`Saved` format 15).
    loaded_indexed_suit_catalogs: &'a sims_sim::CowBox<BTreeMap<String, String>>,
    person_outfit_meta: BTreeMap<u16, sims_sim::PersonOutfitMeta>,
    /// Non-zero stored animator placement offsets (`+0x8c..+0x94`, `Saved`
    /// format 16).
    animator_offsets: BTreeMap<u16, [sims_core::F32; 3]>,
    /// Pending home-lot return joiner recovery state (`Saved` format 17).
    deferred_joiners: Option<&'a crate::travel::DeferredJoiners>,
}

/// Writes fixed session globals (`Free Will` 30, `Machine Level` 33,
/// `Current Language` 15) from `session` into `world.globals`.
pub(crate) fn sync_session_globals(world: &mut World, session: &SessionState) {
    if let Some(slot) = world.globals.get_mut(GLOBAL_FREE_WILL) {
        *slot = i16::from(session.config.free_will);
    }
    if let Some(slot) = world.globals.get_mut(GLOBAL_MACHINE_LEVEL) {
        *slot = session.config.machine_level;
    }
    if let Some(slot) = world.globals.get_mut(GLOBAL_LANGUAGE) {
        *slot = session.config.sim_language;
    }
}

fn sync_pause_global(world: &mut World, paused: bool) {
    if let Some(slot) = world.globals.get_mut(GLOBAL_PAUSED) {
        *slot = i16::from(paused);
    }
}

/// Applies one non-dialog/non-selection [`StampedCommand`] to `session`
/// matching [`SessionState::apply_batch`] semantics in exact stamped order.
fn apply_session_command(
    session: &mut SessionState,
    stamped: &StampedCommand,
) -> Result<(), CoopCommandStatus> {
    let issuer = stamped.issuer;
    match &stamped.command {
        Command::PlayerJoined {
            player_id,
            name,
            selected_sim,
            camera_rotation,
            endpoint_hint,
            transport_addr,
        } => {
            if issuer != session.host_id {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::HostOnly,
                ));
            }
            if session.players.contains_key(player_id) {
                return Err(CoopCommandStatus::IgnoredBySession(
                    CommandIgnoreReason::RedundantMembershipChange,
                ));
            }
            if player_id.0 >= session.next_player_id {
                session.next_player_id = player_id.0.saturating_add(1);
            }
            let canonical_transport = transport_addr.clone().or_else(|| {
                endpoint_hint.as_deref().map(|hint| {
                    InviteTicket::decode_string(hint)
                        .map(|ticket| ticket.endpoint_addr().id.to_string())
                        .unwrap_or_else(|_| hint.to_string())
                })
            });
            session.players.insert(
                *player_id,
                sims_net::PerPlayerState {
                    player_id: *player_id,
                    name: name.clone(),
                    role: PlayerRole::Peer,
                    mode: PlayerMode::Live,
                    selected_sim: *selected_sim,
                    camera_rotation: camera_rotation.normalized(),
                    endpoint_hint: endpoint_hint.clone(),
                    transport_addr: canonical_transport,
                },
            );
            Ok(())
        }
        Command::PlayerLeft { player_id, .. } => {
            if issuer != session.host_id {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::HostOnly,
                ));
            }
            if session.players.remove(player_id).is_none() {
                return Err(CoopCommandStatus::IgnoredBySession(
                    CommandIgnoreReason::RedundantMembershipChange,
                ));
            }
            session.clear_focus_pause_owned_by(*player_id);
            Ok(())
        }
        Command::HostChanged { new_host, epoch } => {
            if issuer != session.host_id && issuer != *new_host {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::HostOnly,
                ));
            }
            if !session.players.contains_key(new_host) {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            }
            for player in session.players.values_mut() {
                player.role = if player.player_id == *new_host {
                    PlayerRole::Host
                } else {
                    PlayerRole::Peer
                };
            }
            session.host_id = *new_host;
            if *epoch > session.epoch {
                session.epoch = *epoch;
            }
            Ok(())
        }
        Command::SetHostSpeedLock { locked } => {
            if issuer != session.host_id {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::HostOnly,
                ));
            }
            session.time.host_speed_lock = *locked;
            session.config.host_speed_lock = *locked;
            Ok(())
        }
        Command::SetSpeed { speed } => {
            if !session.players.contains_key(&issuer) {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            }
            if session.time.host_speed_lock && issuer != session.host_id {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::SpeedLockedByHost,
                ));
            }
            session.time.speed = SimSpeed::new(speed.value());
            session.time.last_speed_change_by = Some(issuer);
            Ok(())
        }
        Command::SetPaused { paused } => {
            if !session.players.contains_key(&issuer) {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            }
            if session.time.host_speed_lock && issuer != session.host_id {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::SpeedLockedByHost,
                ));
            }
            session.time.explicit_pause = *paused;
            session.time.explicit_pause_by = Some(issuer);
            session.time.explicit_pause_gen = session.time.explicit_pause_gen.wrapping_add(1);
            session.time.explicit_pause_epoch = session.epoch;
            session.time.explicit_pause_is_focus = false;
            Ok(())
        }
        Command::AcquireFocusPause {
            max_explicit_pause_epoch,
        } => {
            if !session.players.contains_key(&issuer) {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            }
            if session.time.host_speed_lock && issuer != session.host_id {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::SpeedLockedByHost,
                ));
            }
            if max_explicit_pause_epoch
                .is_some_and(|epoch| session.time.explicit_pause_epoch >= epoch)
            {
                return Err(CoopCommandStatus::IgnoredBySession(
                    CommandIgnoreReason::StaleFocusPause,
                ));
            }
            if !session.is_paused() {
                session.time.explicit_pause = true;
                session.time.explicit_pause_by = Some(issuer);
                session.time.explicit_pause_gen = session.time.explicit_pause_gen.wrapping_add(1);
                session.time.explicit_pause_epoch = session.epoch;
                session.time.explicit_pause_is_focus = true;
                Ok(())
            } else {
                Err(CoopCommandStatus::IgnoredBySession(
                    CommandIgnoreReason::StaleFocusPause,
                ))
            }
        }
        Command::ReleaseFocusPause { expected_gen } => {
            if !session.players.contains_key(&issuer) {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            }
            if session.time.explicit_pause
                && session.time.explicit_pause_is_focus
                && session.time.explicit_pause_by == Some(issuer)
                && session.time.explicit_pause_gen == *expected_gen
            {
                session.time.explicit_pause = false;
                session.time.explicit_pause_by = Some(issuer);
                session.time.explicit_pause_gen = session.time.explicit_pause_gen.wrapping_add(1);
                session.time.explicit_pause_epoch = session.epoch;
                session.time.explicit_pause_is_focus = false;
                Ok(())
            } else {
                Err(CoopCommandStatus::IgnoredBySession(
                    CommandIgnoreReason::StaleFocusPause,
                ))
            }
        }
        Command::SetFreeWill { enabled } => {
            if !session.players.contains_key(&issuer) {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            }
            session.config.free_will = *enabled;
            Ok(())
        }
        Command::SetCameraRotation { rotation } => {
            let Some(player) = session.players.get_mut(&issuer) else {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            };
            player.camera_rotation = rotation.normalized();
            Ok(())
        }
        Command::SetMode { mode } => {
            let Some(player) = session.players.get_mut(&issuer) else {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            };
            player.mode = *mode;
            Ok(())
        }
        Command::SelectPerson { .. }
        | Command::AnswerBlockingDialog { .. }
        | Command::AnswerNonModalDialog { .. }
        | Command::AnswerNonModalPrompt { .. }
        | Command::SimActionPick { .. }
        | Command::SimActionCancel { .. }
        | Command::BuyBuild(_)
        | Command::TriggerEventOwnerIcon => {
            if !session.players.contains_key(&issuer) {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            }
            Ok(())
        }
    }
}

/// Resolves a 16-bit wire cancel UID to the exact `i32` UID on `sim_id`'s
/// active/queued interactions (at most 9 actions), supporting `action_serial >
/// 32767` cleanly while deterministically refusing any ambiguous 16-bit wrap
/// collision.
fn resolve_cancel_uid(world: &World, sim_id: u16, wire_uid: i16) -> Result<Option<i32>, String> {
    let Some(person) = world.objects.get(&sim_id).and_then(|o| o.person.as_ref()) else {
        return Err(format!("object {sim_id} is not a person on the lot"));
    };
    let mut matches = Vec::new();
    let mut check = |uid: i32| {
        if uid != 0 && (uid as i16) == wire_uid && !matches.contains(&uid) {
            matches.push(uid);
        }
    };
    check(person.active.uid);
    for queued in &person.queue {
        check(queued.uid);
    }
    match matches.len() {
        0 => Ok(None),
        1 => Ok(Some(matches[0])),
        _ => Err(format!(
            "ambiguous 16-bit cancel UID {wire_uid} matches multiple interactions {matches:?} on \
             Sim {sim_id}"
        )),
    }
}

impl Lot {
    /// Seeds a freshly created [`SessionState`] from this loaded lot's initial
    /// host selection, camera rotation, speed, and fixed session globals
    /// (`Free Will`, `Current Language`, `Machine Level`).
    ///
    /// Calling this on the host before starting a co-op session ensures the
    /// initial host state matches single-player load state with zero selection
    /// or speed churn on tick 1.
    pub fn sync_initial_coop_session(&self, session: &mut SessionState) {
        if let Some(host) = session.players.get_mut(&session.host_id) {
            host.selected_sim = self.world.selected();
            host.camera_rotation = CameraRotation::new(self.view_rotation);
        }
        session.config.free_will = self
            .world
            .globals
            .get(GLOBAL_FREE_WILL)
            .copied()
            .unwrap_or(1)
            != 0;
        session.config.sim_language = self
            .world
            .globals
            .get(GLOBAL_LANGUAGE)
            .copied()
            .unwrap_or(1);
        session.config.machine_level = self
            .world
            .globals
            .get(GLOBAL_MACHINE_LEVEL)
            .copied()
            .unwrap_or(2);
        session.time.speed = SimSpeed::new(self.world.speed());
    }

    /// Builds default co-op [`BuildPrices`] from this lot's loaded surface
    /// catalogs (`self.surfaces`) and built-in wall style prices.
    ///
    /// For full built-in floor/wallpaper pricing from `GameData/Build.iff`,
    /// construct [`BuildPrices`] via [`build_prices_from_install`] and pass it
    /// to [`CoopVmContext::with_build_prices`].
    pub fn default_coop_build_prices(&self) -> BuildPrices {
        default_build_prices_from_surfaces(&self.surfaces)
    }

    /// Attaches a co-op [`SessionState`] to this lot, installing the
    /// authoritative co-op [`Frames`] schedule, suppressing single-player
    /// Tutorial/Help System controllers, enabling interactive blocking dialog
    /// waits (`Lot::wait_for_answers`), and synchronizing fixed session globals,
    /// host camera rotation, host selection, mode, pause, and speed.
    ///
    /// Note: without an [`Install`] handle, built-in floor/wallpaper prices from
    /// `GameData/Build.iff` are not populated (only plug-in `.flr`/`.wll` prices
    /// and wall style prices are loaded), and co-op Build edits referencing
    /// unpriced built-in patterns are refused deterministically. For full
    /// install-backed pricing, use [`Self::attach_coop_with_install`].
    pub fn attach_coop(&mut self, session: SessionState) -> Result<(), OrderError> {
        self.attach_coop_context(CoopVmContext::new(session))
    }

    /// Attaches a co-op [`SessionState`] to this lot with full catalog
    /// [`BuildPrices`] loaded from `install` (`GameData/Build.iff`) and
    /// `self.surfaces`.
    pub fn attach_coop_with_install(
        &mut self,
        session: SessionState,
        install: &Install,
    ) -> Result<(), OrderError> {
        let prices = build_prices_from_install(install, &self.surfaces);
        self.attach_coop_context(CoopVmContext::new(session).with_build_prices(prices))
    }

    /// Attaches a preconfigured [`CoopVmContext`] to this lot.
    pub fn attach_coop_context(&mut self, mut ctx: CoopVmContext) -> Result<(), OrderError> {
        self.ready()?;
        if self
            .world
            .globals
            .get(GLOBAL_TUTORIAL)
            .copied()
            .unwrap_or(0)
            != 0
        {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(
                    "tutorial lots are single-player only and cannot be attached in co-op mode"
                        .into(),
                ),
            }));
        }
        if ctx.build_prices.styles.is_empty()
            && ctx.build_prices.floors.is_empty()
            && ctx.build_prices.walls.is_empty()
        {
            ctx.build_prices = self.default_coop_build_prices();
        }
        self.wait_for_answers();
        self.frames = ctx.frames.clone();
        self.disable_coop_tutorial_and_help();
        self.sanitize_session_selections(&mut ctx.session);
        self.enforce_emergency_live_mode(&mut ctx.session);
        self.sync_world_from_session(&mut ctx, true)?;
        ctx.non_modal_prompts.sync(&self.non_modal_dialogs());
        self.deferred_offline_sync = None;
        self.coop = Some(ctx);
        Ok(())
    }

    /// Deterministically parks single-player Tutorial and Help System
    /// controllers (non-person objects whose linked library uses opcode 10
    /// `Tutorial` or opcode 34 `UI Effect`, per `docs/vision.md` line 153) so
    /// single-player help prompts never pause a co-op lot.
    fn disable_coop_tutorial_and_help(&mut self) {
        let mut parked_ids = BTreeSet::new();
        for (&id, obj) in &self.world.objects {
            if obj.person.is_some() {
                continue;
            }
            let Some(def) = self.catalog.object(obj.guid) else {
                continue;
            };
            let Some(library) = self.program.libraries.get(&def.resource) else {
                continue;
            };
            let is_tutorial_or_help = library.behaviors.values().any(|beh| {
                beh.instructions
                    .iter()
                    .any(|ins| ins.opcode == OPCODE_TUTORIAL || ins.opcode == OPCODE_UI_EFFECT)
            });
            if is_tutorial_or_help {
                parked_ids.insert(id);
            }
        }
        if parked_ids.is_empty() {
            return;
        }
        for &id in &parked_ids {
            if let Some(obj) = self.world.objects.get_mut(&id) {
                obj.set_flags(SCHEDULER_READY, false);
            }
            if self.world.event_owner == id {
                self.world.event_owner = 0;
            }
        }
        self.world
            .dialogs
            .records
            .retain(|rec| !parked_ids.contains(&rec.caller));
    }

    /// Detaches and returns the active [`CoopVmContext`], restoring
    /// single-player execution (`coop == None`) and reconciling global 17 to
    /// the session's committed manual pause state.
    pub fn detach_coop(&mut self) -> Option<CoopVmContext> {
        self.detach_coop_with_local_mode(None)
    }

    /// Like [`Lot::detach_coop`], also reconciling the detached lot to the
    /// local player's committed [`PanelMode`] (e.g. restoring Live when another
    /// player held Buy/Build, or applying a local Buy/Build switch that
    /// committed while a blocking dialog froze the VM). When a blocking dialog
    /// has frozen `self.world`, both the mode and manual pause state are
    /// deferred until the interrupted dialog tick finishes replaying offline.
    pub fn detach_coop_with_local_mode(
        &mut self,
        local_mode: Option<PanelMode>,
    ) -> Option<CoopVmContext> {
        let ctx = self.coop.take()?;
        let manual_pause =
            ctx.session.time.explicit_pause && !ctx.session.time.explicit_pause_is_focus;
        if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
            self.deferred_offline_sync = Some(crate::boot::DeferredOfflineSync {
                manual_pause,
                mode: local_mode,
            });
        } else {
            self.deferred_offline_sync = None;
            if let Some(mode) = local_mode
                && self.mode() != mode
                && self.set_mode(mode).is_err()
            {
                crate::buy::write_mode_global(&mut self.world, mode);
            }
            sync_pause_global(&mut self.world, manual_pause);
        }
        Some(ctx)
    }

    /// Read-only access to the attached [`CoopVmContext`], if any.
    pub fn coop(&self) -> Option<&CoopVmContext> {
        self.coop.as_ref()
    }

    /// Mutable access to the attached [`CoopVmContext`], if any.
    pub fn coop_mut(&mut self) -> Option<&mut CoopVmContext> {
        self.coop.as_mut()
    }

    /// Executes an authoritative [`AppliedBatch`] (produced by
    /// `LockstepNode::step_next_tick`) against this lot in exact stamped
    /// command order, validating tick and epoch continuity and keeping
    /// `session` synchronized with any VM-validated selections, dialog
    /// answers, script-driven selection changes, or newly opened blocking
    /// modal dialogs.
    pub fn apply_coop_batch(
        &mut self,
        batch: &AppliedBatch,
        session: &mut SessionState,
    ) -> Result<CoopBatchReport, CoopError> {
        let Some(mut ctx) = self.coop.take() else {
            return Err(CoopError::NotAttached);
        };

        // Validate tick and epoch continuity so duplicate or out-of-order
        // externally supplied batches can never execute twice.
        let expected_tick = ctx.session.current_tick.next();
        if batch.tick != expected_tick {
            self.coop = Some(ctx);
            return Err(CoopError::Session(SessionError::UnexpectedTick {
                expected: expected_tick,
                actual: batch.tick,
            }));
        }
        if session.current_tick != batch.tick {
            self.coop = Some(ctx);
            return Err(CoopError::Session(SessionError::UnexpectedTick {
                expected: batch.tick,
                actual: session.current_tick,
            }));
        }
        let batch_has_host_changed = batch
            .commands
            .iter()
            .any(|c| matches!(c.stamped.command, Command::HostChanged { .. }));
        if batch.epoch < ctx.session.epoch {
            let expected = ctx.session.epoch;
            self.coop = Some(ctx);
            return Err(CoopError::Session(SessionError::EpochMismatch {
                expected,
                actual: batch.epoch,
            }));
        }
        if batch.epoch > session.epoch || (!batch_has_host_changed && batch.epoch != session.epoch)
        {
            let expected = session.epoch;
            self.coop = Some(ctx);
            return Err(CoopError::Session(SessionError::EpochMismatch {
                expected,
                actual: batch.epoch,
            }));
        }
        // Reconcile out-of-band host failover (`LockstepNode` host promotion)
        // that may have advanced `session.epoch`, changed `host_id`, and
        // removed unreachable failover candidates before `batch` ran. Reject
        // arbitrary future epochs that are not backed by an actual failover to
        // a known surviving player (or an in-band `HostChanged`).
        if !batch_has_host_changed && session.epoch > ctx.session.epoch {
            let old_host = ctx.session.host_id;
            if session.host_id == old_host || !ctx.session.players.contains_key(&session.host_id) {
                let expected = ctx.session.epoch;
                self.coop = Some(ctx);
                return Err(CoopError::Session(SessionError::EpochMismatch {
                    expected,
                    actual: session.epoch,
                }));
            }
            let _ = ctx.session.promote_host(session.host_id);
            ctx.activity_owners.retain(|_, owner| *owner != old_host);
            // Also remove any unreachable candidates dropped by lockstep
            // failover (preserving players removed by an in-batch `PlayerLeft`
            // so sequential batch replay processes them in exact order).
            let batch_left_players: BTreeSet<PlayerId> = batch
                .commands
                .iter()
                .filter_map(|c| match c.stamped.command {
                    Command::PlayerLeft { player_id, .. } => Some(player_id),
                    _ => None,
                })
                .collect();
            let failover_removed: Vec<PlayerId> = ctx
                .session
                .players
                .keys()
                .copied()
                .filter(|pid| {
                    !session.players.contains_key(pid) && !batch_left_players.contains(pid)
                })
                .collect();
            for gone in failover_removed {
                ctx.session.players.remove(&gone);
                ctx.session.clear_focus_pause_owned_by(gone);
                ctx.activity_owners.retain(|_, owner| *owner != gone);
            }
            ctx.session.epoch = session.epoch;
        } else if batch_has_host_changed && batch.epoch > ctx.session.epoch {
            let old_host = ctx.session.host_id;
            let pre_batch_host = batch
                .commands
                .iter()
                .find_map(|c| match c.stamped.command {
                    Command::HostChanged { .. }
                        if c.stamped.issuer != old_host
                            && ctx.session.players.contains_key(&c.stamped.issuer) =>
                    {
                        Some(c.stamped.issuer)
                    }
                    _ => None,
                })
                .unwrap_or(session.host_id);
            if pre_batch_host == old_host || !ctx.session.players.contains_key(&pre_batch_host) {
                let expected = ctx.session.epoch;
                self.coop = Some(ctx);
                return Err(CoopError::Session(SessionError::EpochMismatch {
                    expected,
                    actual: batch.epoch,
                }));
            }
            let _ = ctx.session.promote_host(pre_batch_host);
            ctx.activity_owners.retain(|_, owner| *owner != old_host);
            let batch_left_players: BTreeSet<PlayerId> = batch
                .commands
                .iter()
                .filter_map(|c| match c.stamped.command {
                    Command::PlayerLeft { player_id, .. } => Some(player_id),
                    _ => None,
                })
                .collect();
            let failover_removed: Vec<PlayerId> = ctx
                .session
                .players
                .keys()
                .copied()
                .filter(|pid| {
                    !session.players.contains_key(pid) && !batch_left_players.contains(pid)
                })
                .collect();
            for gone in failover_removed {
                ctx.session.players.remove(&gone);
                ctx.session.clear_focus_pause_owned_by(gone);
                ctx.activity_owners.retain(|_, owner| *owner != gone);
            }
            ctx.session.epoch = batch.epoch;
        }

        let result = self.execute_coop_batch(batch, &mut ctx, session);
        self.coop = Some(ctx);
        result
    }

    /// Reconciles out-of-band lockstep host failover (`HostPromoted` /
    /// `HostChanged`) into the attached [`CoopVmContext`] immediately when the
    /// session epoch advances, BEFORE any failover snapshot is captured or the
    /// next lockstep tick runs.
    ///
    /// Keeps `ctx.session`, `ctx.activity_owners`, and `self.view_rotation`
    /// aligned with the promoted host's [`SessionState`] so:
    /// - A failover snapshot captured before `T + 1` produces the exact same
    ///   [`Self::coop_world_hash`] on the promoted host and on the restoring
    ///   peer (even when the old and new hosts had different camera rotations).
    /// - Departed players' `activity_owners` entries are pruned identically on
    ///   both the promoted host and peers resuming via snapshot or same-tick
    ///   continuation.
    pub fn reconcile_coop_failover(&mut self, session: &SessionState) {
        let Some(ctx) = self.coop.as_mut() else {
            return;
        };
        if session.epoch <= ctx.session.epoch {
            return;
        }
        let old_host = ctx.session.host_id;
        if session.host_id == old_host || !ctx.session.players.contains_key(&session.host_id) {
            return;
        }
        let _ = ctx.session.promote_host(session.host_id);
        ctx.activity_owners.retain(|_, owner| *owner != old_host);
        let failover_removed: Vec<PlayerId> = ctx
            .session
            .players
            .keys()
            .copied()
            .filter(|pid| !session.players.contains_key(pid))
            .collect();
        for gone in failover_removed {
            ctx.session.players.remove(&gone);
            ctx.session.clear_focus_pause_owned_by(gone);
            ctx.activity_owners.retain(|_, owner| *owner != gone);
        }
        ctx.session.epoch = session.epoch;
        self.view_rotation = ctx.host_camera_rotation();
    }

    /// Convenience wrapper when this [`Lot`] owns its [`SessionState`]
    /// directly: applies `batch` to `self.coop.session` and executes it.
    pub fn apply_coop_tick_batch(
        &mut self,
        batch: &TickBatch,
    ) -> Result<CoopBatchReport, CoopError> {
        let Some(mut ctx) = self.coop.take() else {
            return Err(CoopError::NotAttached);
        };
        let mut session = ctx.session.clone();
        let applied = match session.apply_batch(batch) {
            Ok(applied) => applied,
            Err(err) => {
                self.coop = Some(ctx);
                return Err(CoopError::Session(err));
            }
        };
        let result = self.execute_coop_batch(&applied, &mut ctx, &mut session);
        ctx.session = session;
        self.coop = Some(ctx);
        result
    }

    /// Whether the lot is currently waiting on either an ordinary modal dialog
    /// or a special panel (`Dialog` kinds `5..=15`).
    fn has_pending_dialog(&self) -> bool {
        self.asking.is_some() || self.asking_special_panel.is_some()
    }

    fn execute_coop_batch(
        &mut self,
        batch: &AppliedBatch,
        ctx: &mut CoopVmContext,
        session: &mut SessionState,
    ) -> Result<CoopBatchReport, CoopError> {
        // Ensure local `self.frames` always matches the authoritative co-op
        // frame schedule before running commands or stepping.
        self.frames = ctx.frames.clone();

        // Start from the exact pre-batch session and replay every command
        // sequentially in host-stamped order so early commands never observe
        // future commands in the same batch and VM-rejected selections/dialog
        // answers never clobber valid state.
        let mut running_session = ctx.session.clone();
        // Track active emergencies across the entire batch, including any fire
        // registered in a suspended mid-tick dialog snapshot (`self.asking` /
        // `self.asking_special_panel`) before `AnswerBlockingDialog` clears it
        // to replay the tick.
        let mut emergency_seen = self.has_active_emergency();
        self.enforce_emergency_live_mode_if(emergency_seen, &mut running_session);
        ctx.session = running_session.clone();

        let mut command_results = Vec::with_capacity(batch.commands.len());
        let mut script_changes: BTreeMap<PlayerId, Option<u16>> = BTreeMap::new();
        let mut command_sounds = Vec::new();
        let mut command_ui_effects = Vec::new();
        let mut command_masks_rebuilt = 0u8;
        let mut command_non_modal_shown = Vec::new();
        ctx.removals.clear();
        for item in &batch.commands {
            let stamped = &item.stamped;
            emergency_seen |= self.has_active_emergency();
            let status = self.execute_single_coop_command(
                batch.tick,
                stamped,
                ctx,
                &mut running_session,
                &mut script_changes,
                emergency_seen,
                &mut command_sounds,
                &mut command_ui_effects,
                &mut command_masks_rebuilt,
                &mut command_non_modal_shown,
            );
            // A command's deletions (a sale) are kept as it commits, so a
            // step that fails later loses none of them.
            self.removed.append(&mut ctx.removals);
            emergency_seen |= self.has_active_emergency();
            command_results.push((stamped.clone(), status));
        }

        running_session.current_tick = batch.tick;
        self.sanitize_session_selections(&mut running_session);
        self.enforce_emergency_live_mode_if(
            emergency_seen || self.has_active_emergency(),
            &mut running_session,
        );
        ctx.session = running_session.clone();

        // Sync globals, mode, pause, host camera, and host plumbob when not
        // frozen on a dialog tick (best-effort so callback errors never strand
        // VM tick continuity behind lockstep).
        if ctx.frozen_dialog.is_none() && !self.has_pending_dialog() && !self.answered {
            let apply_speed = ctx.pending_speed_sync;
            let before_sync = snapshot_selections(&ctx.session);
            self.sync_world_from_session_best_effort(ctx, apply_speed);
            record_selection_deltas(&before_sync, &ctx.session, &mut script_changes);
            running_session = ctx.session.clone();
            ctx.pending_speed_sync = false;
        }
        // So are a mode change's (leaving Buy Mode purges what was sold).
        self.removed.append(&mut ctx.removals);

        let mut stepped = false;
        let mut update = None;
        let mut opened_dialog = None;
        let mut opened_special_panel = None;

        if !running_session.is_paused() && !self.has_pending_dialog() {
            let play_mode = ctx.play_mode;
            let was_frozen = ctx.frozen_dialog.is_some();
            let frozen = ctx
                .frozen_dialog
                .clone()
                .unwrap_or_else(|| FrozenDialogTick {
                    session: running_session.clone(),
                    activity_owners: ctx.activity_owners.clone(),
                    free_will: running_session.config.free_will,
                    intervening_selections: BTreeSet::new(),
                });

            // Build the exact step context from `frozen` so live replay and
            // snapshot restore execute with bit-for-bit identical pre-tick
            // inputs (session, activity_owners, free_will).
            let mut step_ctx = ctx.clone();
            step_ctx.session = frozen.session.clone();
            step_ctx.activity_owners = frozen.activity_owners.clone();
            if let Some(slot) = self.world.globals.get_mut(GLOBAL_FREE_WILL) {
                *slot = i16::from(frozen.free_will);
            }

            let pre_step_selections = snapshot_selections(&step_ctx.session);

            // Install `step_ctx` on `self.coop` so `step_in` threads it into
            // `Interpreter` and rolls it back atomically on `Stop::Asks`.
            self.coop = Some(step_ctx);
            let step_result = self.step_in(play_mode);
            let updated_step_ctx = self.coop.take().unwrap_or_else(|| ctx.clone());

            match step_result {
                Ok(upd) => {
                    stepped = true;
                    ctx.frozen_dialog = None;

                    if was_frozen {
                        // Explicit merge policy after replaying an interrupted
                        // dialog tick:
                        // 1. Apply any new activity_owners created during the
                        //    replayed tick that weren't removed by departures.
                        for (&obj_id, &owner) in &updated_step_ctx.activity_owners {
                            if running_session.players.contains_key(&owner)
                                && !ctx.activity_owners.contains_key(&obj_id)
                            {
                                ctx.activity_owners.insert(obj_id, owner);
                            }
                        }
                        // 2. For every player whose selection was rewritten by
                        //    a script during the replayed tick, apply the
                        //    script's new selection ONLY if that player did not
                        //    issue an accepted `SelectPerson` while the tick
                        //    was frozen (even if they reselected the original
                        //    Sim or switched away and back).
                        for (&pid, post_player) in &updated_step_ctx.session.players {
                            let pre_sel = pre_step_selections.get(&pid).copied().flatten();
                            let post_sel = post_player.selected_sim;
                            if post_sel != pre_sel
                                && !frozen.intervening_selections.contains(&pid)
                                && let Some(live_player) = running_session.players.get_mut(&pid)
                            {
                                live_player.selected_sim = post_sel;
                                script_changes.insert(pid, post_sel);
                            }
                        }
                    } else {
                        ctx.activity_owners = updated_step_ctx.activity_owners;
                        record_selection_deltas(
                            &pre_step_selections,
                            &updated_step_ctx.session,
                            &mut script_changes,
                        );
                        running_session = updated_step_ctx.session;
                    }

                    // Prune deleted objects from both `ctx.activity_owners` and
                    // `running_session` selections.
                    let before_prune = snapshot_selections(&running_session);
                    ctx.session = running_session.clone();
                    for &removed_id in &upd.removed {
                        ctx.remove_object(removed_id);
                    }
                    running_session = ctx.session.clone();
                    self.sanitize_session_selections(&mut running_session);
                    self.enforce_emergency_live_mode(&mut running_session);
                    record_selection_deltas(&before_prune, &running_session, &mut script_changes);
                    ctx.session = running_session.clone();

                    // Reconcile all post-replay / intervening session state
                    // (`FreeWill`, `Mode`, `Pause`, `HostCamera`,
                    // `HostPlumbob`, plus `Speed` ONLY if an explicit
                    // `Command::SetSpeed` arrived while frozen so residential
                    // idle-speed transitions from the replayed tick are never
                    // overwritten).
                    let apply_speed = ctx.pending_speed_sync;
                    let before_post = snapshot_selections(&ctx.session);
                    self.sync_world_from_session_best_effort(ctx, apply_speed);
                    record_selection_deltas(&before_post, &ctx.session, &mut script_changes);
                    running_session = ctx.session.clone();
                    ctx.pending_speed_sync = false;
                    ctx.non_modal_prompts.sync(&self.non_modal_dialogs());

                    update = Some(upd);
                }
                Err(StepError::Asking { .. }) => {
                    if let Some(asking) = self.asking.as_ref() {
                        let dialog_id = DialogId(ctx.next_dialog_id);
                        ctx.next_dialog_id = ctx.next_dialog_id.saturating_add(1);
                        ctx.active_dialog = Some(dialog_id);
                        ctx.active_special_panel = None;
                        // Preserve the ORIGINAL frozen pre-tick context across
                        // every dialog or special panel in this interrupted tick.
                        if ctx.frozen_dialog.is_none() {
                            ctx.frozen_dialog = Some(frozen);
                        }
                        let shown = asking.shown.clone();
                        running_session.open_blocking_dialog(dialog_id, shown.object, batch.tick);
                        ctx.session = running_session.clone();
                        opened_dialog = Some((dialog_id, shown));
                    } else if let Some(asking_sp) = self.asking_special_panel.as_ref() {
                        let dialog_id = DialogId(ctx.next_dialog_id);
                        ctx.next_dialog_id = ctx.next_dialog_id.saturating_add(1);
                        let shown = asking_sp.shown.clone();
                        ctx.active_dialog = None;
                        ctx.active_special_panel = Some((dialog_id, shown.clone()));
                        if ctx.frozen_dialog.is_none() {
                            ctx.frozen_dialog = Some(frozen);
                        }
                        running_session.open_blocking_dialog(
                            dialog_id,
                            shown.request.caller_object().unwrap_or(0),
                            batch.tick,
                        );
                        ctx.session = running_session.clone();
                        opened_special_panel = Some((dialog_id, shown));
                    }
                }
                Err(err) => {
                    *session = running_session;
                    ctx.session = session.clone();
                    return Err(CoopError::Step(err));
                }
            }
        }

        // A batch with no tick (paused, or waiting on a dialog) may still
        // have answered a prompt: the caller's next shown record, if any,
        // gets its number now, so it can be answered before the game goes
        // on. An answer later in the same batch to the prompt just ended
        // already found none.
        if !stepped {
            ctx.non_modal_prompts.sync(&self.non_modal_dialogs());
        }

        // Write our exact sequentially-validated session back to the caller.
        *session = running_session;
        ctx.session = session.clone();

        let script_selection_changes: Vec<(PlayerId, Option<u16>)> =
            script_changes.into_iter().collect();

        // The step's deletions reach the UI through `update.ui_effects`.
        ctx.removals.clear();

        // Install `ctx` briefly so `coop_world_hash` includes all `ctx` metadata.
        self.coop = Some(ctx.clone());
        let world_hash = self.coop_world_hash();
        let _ = self.coop.take();
        let state_fingerprint = session.combined_fingerprint(world_hash);

        Ok(CoopBatchReport {
            tick: batch.tick,
            stepped,
            update,
            opened_dialog,
            opened_special_panel,
            command_results,
            script_selection_changes,
            command_sounds,
            command_ui_effects,
            command_masks_rebuilt,
            command_non_modal_shown,
            world_hash,
            state_fingerprint,
        })
    }

    /// Answers `caller`'s shown non-modal record if it still has
    /// `operands`, ending its prompt ([`NonModalPrompts`]).
    fn answer_non_modal_command(
        &mut self,
        ctx: &mut CoopVmContext,
        caller: u16,
        operands: [u8; 8],
        answer: &DialogAnswer,
    ) -> CoopCommandStatus {
        match self.answer_non_modal_in_coop(caller, operands, answer.status, answer.text.clone()) {
            Ok(()) => {
                ctx.non_modal_prompts.answered(caller);
                CoopCommandStatus::Applied
            }
            // Answered first by another player, closed by its caller, or
            // shown again with other operands.
            Err(NonModalAnswerError::NotShown { .. } | NonModalAnswerError::Replaced { .. }) => {
                CoopCommandStatus::IgnoredBySession(CommandIgnoreReason::DialogAlreadyAnswered)
            }
            Err(err) => CoopCommandStatus::Refused(err.to_string()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_single_coop_command(
        &mut self,
        tick: Tick,
        stamped: &StampedCommand,
        ctx: &mut CoopVmContext,
        session: &mut SessionState,
        script_changes: &mut BTreeMap<PlayerId, Option<u16>>,
        emergency_active: bool,
        command_sounds: &mut Vec<crate::SoundEvent>,
        command_ui_effects: &mut Vec<crate::UiEffectEvent>,
        command_masks_rebuilt: &mut u8,
        command_non_modal_shown: &mut Vec<u16>,
    ) -> CoopCommandStatus {
        let issuer = stamped.issuer;
        match &stamped.command {
            Command::SelectPerson { sim_id } => {
                if !session.players.contains_key(&issuer) {
                    return CoopCommandStatus::RejectedBySession(
                        CommandRejectReason::UnknownIssuer,
                    );
                }
                if let Some(id) = *sim_id
                    && !self
                        .world
                        .objects
                        .get(&id)
                        .is_some_and(|o| o.person.is_some())
                {
                    // Validate BEFORE mutating `session` so an invalid
                    // selection never clobbers a prior valid selection.
                    return CoopCommandStatus::Refused(format!(
                        "object {id} is not a person on the lot"
                    ));
                }
                let prev_sim = session.players.get(&issuer).and_then(|p| p.selected_sim);
                if let Some(player) = session.players.get_mut(&issuer) {
                    player.selected_sim = *sim_id;
                }
                ctx.session = session.clone();
                if ctx.frozen_dialog.is_none()
                    && !self.has_pending_dialog()
                    && !self.answered
                    && issuer == session.host_id
                {
                    let before = snapshot_selections(&ctx.session);
                    if let Err(err) = self.sync_host_plumbob_with_coop(ctx) {
                        // Roll back the failed host selection atomically so a
                        // callback fault (e.g. occupied indicator slot) never
                        // strands batch tick continuity.
                        if let Some(player) = session.players.get_mut(&issuer) {
                            player.selected_sim = prev_sim;
                        }
                        ctx.session = session.clone();
                        return CoopCommandStatus::Refused(err.to_string());
                    }
                    record_selection_deltas(&before, &ctx.session, script_changes);
                    *session = ctx.session.clone();
                } else if let Some(frozen) = ctx.frozen_dialog.as_mut() {
                    frozen.intervening_selections.insert(issuer);
                }
                CoopCommandStatus::Applied
            }
            Command::AnswerBlockingDialog { dialog_id, answer } => {
                if !session.players.contains_key(&issuer) {
                    return CoopCommandStatus::RejectedBySession(
                        CommandRejectReason::UnknownIssuer,
                    );
                }
                if !session.open_dialogs.contains_key(dialog_id) {
                    return CoopCommandStatus::IgnoredBySession(
                        CommandIgnoreReason::DialogAlreadyAnswered,
                    );
                }
                if ctx
                    .active_special_panel
                    .as_ref()
                    .is_some_and(|(id, _)| id == dialog_id)
                {
                    if self.asking_special_panel.is_none() {
                        ctx.active_special_panel = None;
                        session.open_dialogs.remove(dialog_id);
                        ctx.session = session.clone();
                        return CoopCommandStatus::Refused(
                            "lot is not waiting on a special panel".to_string(),
                        );
                    }
                    let response = match dialog_answer_to_special_panel_response(answer) {
                        Ok(response) => response,
                        Err(msg) => return CoopCommandStatus::Refused(msg),
                    };
                    return match self.answer_special_panel_inner(response, false) {
                        Ok(()) => {
                            if !self.answered_emergency
                                && self.world.fires.is_empty()
                                && self.player.len() + self.special_panel_responses.len() > 1
                            {
                                let prev_coop = self.coop.replace(ctx.clone());
                                self.probe_answered_emergency(ctx.play_mode);
                                self.coop = prev_coop;
                            }
                            session.open_dialogs.remove(dialog_id);
                            ctx.active_special_panel = None;
                            ctx.session = session.clone();
                            CoopCommandStatus::DialogAnswered {
                                dialog_id: *dialog_id,
                                winner: issuer,
                            }
                        }
                        Err(SpecialPanelAnswerError::WrongResponse {
                            expected_kind,
                            given,
                        }) => CoopCommandStatus::Refused(format!(
                            "special panel {dialog_id} (kind {expected_kind}) does not accept {given:?}"
                        )),
                        Err(err) => CoopCommandStatus::Refused(err.to_string()),
                    };
                }
                if ctx.active_dialog != Some(*dialog_id) {
                    return CoopCommandStatus::Refused(format!(
                        "no active blocking dialog matching {dialog_id}"
                    ));
                }
                let Some(asking) = self.asking.as_ref() else {
                    ctx.active_dialog = None;
                    session.open_dialogs.remove(dialog_id);
                    ctx.session = session.clone();
                    return CoopCommandStatus::Refused(
                        "lot is not waiting on a dialog".to_string(),
                    );
                };
                // Validate button status BEFORE removing `dialog_id` from
                // `session.open_dialogs` so an invalid answer leaves the dialog
                // open for a later valid answer in the SAME batch!
                let offered = asking.shown.answers;
                if !offered.contains(&answer.status) {
                    return CoopCommandStatus::Refused(format!(
                        "dialog {dialog_id} offers {offered:?}, not {}",
                        answer.status
                    ));
                }
                let vm_answer = Answer {
                    status: answer.status,
                    bitmap_id: answer.bitmap_id,
                    text: answer.text.clone(),
                };
                match self.answer_inner(vm_answer, false) {
                    Ok(()) => {
                        if !self.answered_emergency
                            && self.world.fires.is_empty()
                            && self.player.len() + self.special_panel_responses.len() > 1
                        {
                            let prev_coop = self.coop.replace(ctx.clone());
                            self.probe_answered_emergency(ctx.play_mode);
                            self.coop = prev_coop;
                        }
                        session.open_dialogs.remove(dialog_id);
                        ctx.active_dialog = None;
                        ctx.session = session.clone();
                        CoopCommandStatus::DialogAnswered {
                            dialog_id: *dialog_id,
                            winner: issuer,
                        }
                    }
                    Err(AnswerError::NotOffered { answer, offered }) => CoopCommandStatus::Refused(
                        format!("dialog {dialog_id} offers {offered:?}, not {answer}"),
                    ),
                    Err(err) => CoopCommandStatus::Refused(err.to_string()),
                }
            }
            Command::SetCameraRotation { rotation } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.session = session.clone();
                if issuer == session.host_id
                    && ctx.frozen_dialog.is_none()
                    && !self.has_pending_dialog()
                    && !self.answered
                {
                    self.set_view_rotation(rotation.quarter_turns());
                }
                CoopCommandStatus::Applied
            }
            Command::SetMode { mode } => {
                if matches!(mode, PlayerMode::Buy | PlayerMode::Build) {
                    if !session.players.contains_key(&issuer) {
                        return CoopCommandStatus::RejectedBySession(
                            CommandRejectReason::UnknownIssuer,
                        );
                    }
                    if emergency_active || self.has_active_emergency() {
                        return CoopCommandStatus::Refused(
                            "Buy/Build mode is unavailable during an active fire".into(),
                        );
                    }
                    if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
                        return CoopCommandStatus::IgnoredWhileDialogPending;
                    }
                }
                let prev_mode = session.players.get(&issuer).map(|p| p.mode);
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.session = session.clone();
                if ctx.frozen_dialog.is_none() && !self.has_pending_dialog() && !self.answered {
                    let target_mode = player_mode_to_panel_mode(session.effective_mode());
                    if self.mode() != target_mode {
                        let before = snapshot_selections(&ctx.session);
                        if let Err(err) = self.set_mode_with_coop(target_mode, ctx) {
                            if let (Some(prev), Some(player)) =
                                (prev_mode, session.players.get_mut(&issuer))
                            {
                                player.mode = prev;
                            }
                            ctx.session = session.clone();
                            return CoopCommandStatus::Refused(err.to_string());
                        }
                        record_selection_deltas(&before, &ctx.session, script_changes);
                        *session = ctx.session.clone();
                    }
                    sync_pause_global(&mut self.world, session.is_paused());
                }
                CoopCommandStatus::Applied
            }
            Command::SetPaused { .. }
            | Command::AcquireFocusPause { .. }
            | Command::ReleaseFocusPause { .. } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.session = session.clone();
                if ctx.frozen_dialog.is_none() && !self.has_pending_dialog() && !self.answered {
                    sync_pause_global(&mut self.world, session.is_paused());
                }
                CoopCommandStatus::Applied
            }
            Command::SetSpeed { .. } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.session = session.clone();
                if ctx.frozen_dialog.is_none() && !self.has_pending_dialog() && !self.answered {
                    self.world.set_speed(i32::from(session.time.speed.value()));
                    ctx.pending_speed_sync = false;
                } else {
                    ctx.pending_speed_sync = true;
                }
                CoopCommandStatus::Applied
            }
            Command::SetFreeWill { .. } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.session = session.clone();
                // While a blocking dialog tick is frozen, keep pre-tick
                // `world.globals[30]` untouched so replay and snapshot probes
                // run the exact tick that asked; post-replay sync writes the
                // updated `session.config.free_will`.
                if ctx.frozen_dialog.is_none()
                    && !self.has_pending_dialog()
                    && !self.answered
                    && let Err(err) = self.set_free_will(session.config.free_will)
                {
                    return CoopCommandStatus::Refused(err.to_string());
                }
                CoopCommandStatus::Applied
            }
            Command::SetHostSpeedLock { .. } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.session = session.clone();
                CoopCommandStatus::Applied
            }
            Command::PlayerJoined { player_id, .. } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                if let Some(player) = session.players.get_mut(player_id)
                    && let Some(sim_id) = player.selected_sim
                    && !self
                        .world
                        .objects
                        .get(&sim_id)
                        .is_some_and(|o| o.person.is_some())
                {
                    player.selected_sim = None;
                }
                ctx.session = session.clone();
                CoopCommandStatus::Applied
            }
            Command::PlayerLeft { player_id, .. } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.activity_owners.retain(|_, owner| owner != player_id);
                ctx.session = session.clone();
                if ctx.frozen_dialog.is_none() && !self.has_pending_dialog() && !self.answered {
                    let target_mode = player_mode_to_panel_mode(session.effective_mode());
                    if self.mode() != target_mode {
                        let before = snapshot_selections(&ctx.session);
                        if self.set_mode_with_coop(target_mode, ctx).is_ok() {
                            record_selection_deltas(&before, &ctx.session, script_changes);
                            *session = ctx.session.clone();
                        }
                    }
                    sync_pause_global(&mut self.world, session.is_paused());
                }
                CoopCommandStatus::Applied
            }
            Command::HostChanged { .. } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.session = session.clone();
                if ctx.frozen_dialog.is_none() && !self.has_pending_dialog() && !self.answered {
                    self.set_view_rotation(ctx.host_camera_rotation());
                    let before = snapshot_selections(&ctx.session);
                    if self.sync_host_plumbob_with_coop(ctx).is_ok() {
                        record_selection_deltas(&before, &ctx.session, script_changes);
                        *session = ctx.session.clone();
                    } else if let Some(slot) = self.world.globals.get_mut(GLOBAL_SELECTED) {
                        *slot = ctx
                            .session
                            .players
                            .get(&ctx.session.host_id)
                            .and_then(|p| p.selected_sim)
                            .map_or(0, |id| id as i16);
                    }
                }
                CoopCommandStatus::Applied
            }
            Command::AnswerNonModalDialog {
                caller,
                operands,
                answer,
            } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                // Between ticks, as `0x4370be` answers a press: not while a
                // modal dialog or special panel holds the tick.
                if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
                    return CoopCommandStatus::IgnoredWhileDialogPending;
                }
                self.answer_non_modal_command(ctx, *caller, *operands, answer)
            }
            Command::AnswerNonModalPrompt {
                prompt,
                caller,
                operands,
                answer,
            } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
                    return CoopCommandStatus::IgnoredWhileDialogPending;
                }
                // Only the prompt the player saw: not one its caller shows
                // again after another player's answer, nor another.
                if ctx.non_modal_prompts.prompt(*caller, *operands) != Some(*prompt) {
                    return CoopCommandStatus::IgnoredBySession(
                        CommandIgnoreReason::DialogAlreadyAnswered,
                    );
                }
                self.answer_non_modal_command(ctx, *caller, *operands, answer)
            }
            Command::SimActionPick {
                sim_id,
                target_id,
                menu_index,
                joining,
                args,
            } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
                    return CoopCommandStatus::IgnoredWhileDialogPending;
                }
                if self.mode() != PanelMode::Live {
                    return CoopCommandStatus::Refused(
                        "cannot queue Sim actions while lot is in Buy/Build mode".into(),
                    );
                }
                let Ok(menu) = u32::try_from(*menu_index) else {
                    return CoopCommandStatus::Refused(format!("negative menu index {menu_index}"));
                };
                ctx.session = session.clone();
                let before = snapshot_selections(&ctx.session);
                let status =
                    self.execute_coop_pick(issuer, *sim_id, *target_id, menu, *joining, *args, ctx);
                record_selection_deltas(&before, &ctx.session, script_changes);
                *session = ctx.session.clone();
                status
            }
            Command::SimActionCancel {
                sim_id,
                interaction_uid,
            } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
                    return CoopCommandStatus::IgnoredWhileDialogPending;
                }
                if self.mode() != PanelMode::Live {
                    return CoopCommandStatus::Refused(
                        "cannot cancel Sim actions while lot is in Buy/Build mode".into(),
                    );
                }
                let resolved_uid = match resolve_cancel_uid(&self.world, *sim_id, *interaction_uid)
                {
                    Ok(Some(uid)) => uid,
                    Ok(None) => {
                        return CoopCommandStatus::CancelledInteraction { counted: false };
                    }
                    Err(msg) => return CoopCommandStatus::Refused(msg),
                };
                ctx.session = session.clone();
                let before = snapshot_selections(&ctx.session);
                let status = match self.cancel_with_coop(*sim_id, resolved_uid, ctx) {
                    Ok(counted) => CoopCommandStatus::CancelledInteraction { counted },
                    Err(err) => CoopCommandStatus::Refused(err.to_string()),
                };
                record_selection_deltas(&before, &ctx.session, script_changes);
                *session = ctx.session.clone();
                status
            }
            Command::BuyBuild(edit) => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
                    return CoopCommandStatus::IgnoredWhileDialogPending;
                }
                if emergency_active || self.has_active_emergency() {
                    return CoopCommandStatus::Refused(
                        "Buy/Build edits are unavailable during an active fire".into(),
                    );
                }
                let issuer_mode = session
                    .players
                    .get(&issuer)
                    .map(|p| p.mode)
                    .unwrap_or(PlayerMode::Live);
                let (mode_allowed, expected_mode_desc) = match edit {
                    BuyBuildEdit::BuyObject { .. } => (issuer_mode == PlayerMode::Buy, "Buy"),
                    BuyBuildEdit::MoveObject { .. } | BuyBuildEdit::SellObject { .. } => (
                        matches!(issuer_mode, PlayerMode::Buy | PlayerMode::Build),
                        "Buy or Build",
                    ),
                    BuyBuildEdit::PlaceWall { .. }
                    | BuyBuildEdit::RemoveWall { .. }
                    | BuyBuildEdit::SetFloorTile { .. }
                    | BuyBuildEdit::SetWallpaper { .. }
                    | BuyBuildEdit::SetTerrainHeight { .. } => {
                        (issuer_mode == PlayerMode::Build, "Build")
                    }
                };
                if !mode_allowed {
                    return CoopCommandStatus::Refused(format!(
                        "{issuer} must be in {expected_mode_desc} mode to execute this edit \
                         (currently {issuer_mode:?}, tick {tick})"
                    ));
                }
                if self.mode() == PanelMode::Live {
                    return CoopCommandStatus::Refused(
                        "cannot execute Buy/Build edits while lot is in Live mode".into(),
                    );
                }
                ctx.session = session.clone();
                let before = snapshot_selections(&ctx.session);
                let status = self.execute_coop_buy_build(edit, ctx);
                record_selection_deltas(&before, &ctx.session, script_changes);
                *session = ctx.session.clone();
                status
            }
            Command::TriggerEventOwnerIcon => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
                    return CoopCommandStatus::IgnoredWhileDialogPending;
                }
                ctx.session = session.clone();
                let before = snapshot_selections(&ctx.session);
                let status = self.execute_coop_event_owner_icon(
                    issuer,
                    ctx,
                    command_sounds,
                    command_ui_effects,
                    command_masks_rebuilt,
                    command_non_modal_shown,
                );
                record_selection_deltas(&before, &ctx.session, script_changes);
                *session = ctx.session.clone();
                status
            }
        }
    }

    fn execute_coop_event_owner_icon(
        &mut self,
        issuer: PlayerId,
        ctx: &mut CoopVmContext,
        command_sounds: &mut Vec<crate::SoundEvent>,
        command_ui_effects: &mut Vec<crate::UiEffectEvent>,
        command_masks_rebuilt: &mut u8,
        command_non_modal_shown: &mut Vec<u16>,
    ) -> CoopCommandStatus {
        let owner = self.world.event_owner;
        if owner == 0 {
            return CoopCommandStatus::Applied;
        }
        let Some(owner_obj) = self.world.objects.get(&owner) else {
            return CoopCommandStatus::Applied;
        };
        let Some(def) =
            crate::interpreter::object_definition(&self.catalog, &self.world, owner_obj.guid)
        else {
            return CoopCommandStatus::Applied;
        };
        let tree = match self
            .program
            .named_tree(def.resource, crate::boot::SHOW_SITUATION_INFO_TREE)
        {
            Ok(Some(tree)) => tree,
            Ok(None) => return CoopCommandStatus::Applied,
            Err(message) => {
                return CoopCommandStatus::Refused(format!(
                    "event icon named tree lookup failed: {message}"
                ));
            }
        };
        let mode_before = self.mode();
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let masks_rebuilt = std::cell::Cell::new(0u8);
        let character_names = RefCell::new(self.character_names.clone());
        let dialog_text = RefCell::new(self.last_dialog_text.clone());
        let special_panels = RefCell::new(self.special_panels.clone());
        let coop_cell = RefCell::new(ctx.clone());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            ui_effects: Some(&ui_effects),
            masks_rebuilt: Some(&masks_rebuilt),
            dialog_text: Some(&dialog_text),
            special_panels: Some(&special_panels),
            live_pip: true,
            ..self.coop_interpreter(&sounds, &character_names, &coop_cell)
        };
        let mut world = self.world.clone();
        let prev_dialogs = world.dialogs.records.len();
        if let Err(fault) =
            interpreter.run_tree(&mut world, owner, tree, 0, &[], crate::TURN_BUDGET)
        {
            return CoopCommandStatus::Refused(format!("{fault}"));
        }
        let mut promoted_callers = Vec::new();
        if ctx.play_mode {
            for record in &mut world.dialogs.records[prev_dialogs..] {
                let kind = record.operands[5] & 0x7f;
                if record.status == 0
                    && !crate::primitives::dialog::modal(&record.operands)
                    && kind <= 4
                {
                    record.status = 1; // SHOWN
                    promoted_callers.push(record.caller);
                }
            }
        }
        self.world = world;
        self.character_names = character_names.into_inner();
        self.last_dialog_text = dialog_text.into_inner();
        self.special_panels = special_panels.into_inner();
        *ctx = coop_cell.into_inner();
        // Deletions inside this callback already cleared co-op references at
        // deletion time (`removal.rs:569`) and reach the UI once in order via
        // `command_ui_effects` (`UiEffectEvent::Removed`), so drop the legacy
        // `ctx.removals` copy to avoid double-delivery.
        ctx.removals.clear();
        if !promoted_callers.is_empty() {
            // Invalidate any replaced prompt ID for each promoted caller and
            // assign fresh IDs immediately before the next stamped command in
            // this batch executes.
            for &caller in &promoted_callers {
                ctx.non_modal_prompts.answered(caller);
            }
            ctx.non_modal_prompts.sync(&self.non_modal_dialogs());
            command_non_modal_shown.extend(promoted_callers);
        }
        // Propagate any callback-driven mode transition into authoritative
        // session state so batch reconciliation preserves it deterministically.
        let mode_after = self.mode();
        if mode_after != mode_before {
            match mode_after {
                PanelMode::Live | PanelMode::Camera => {
                    for player in ctx.session.players.values_mut() {
                        if matches!(player.mode, PlayerMode::Buy | PlayerMode::Build) {
                            player.mode = PlayerMode::Live;
                        }
                    }
                }
                PanelMode::Buy if !self.has_active_emergency() => {
                    if let Some(player) = ctx.session.players.get_mut(&issuer) {
                        player.mode = PlayerMode::Buy;
                    }
                }
                PanelMode::Build if !self.has_active_emergency() => {
                    if let Some(player) = ctx.session.players.get_mut(&issuer) {
                        player.mode = PlayerMode::Build;
                    }
                }
                _ => {}
            }
        }
        command_sounds.extend(sounds.into_inner());
        command_ui_effects.extend(ui_effects.into_inner());
        *command_masks_rebuilt |= masks_rebuilt.get();
        CoopCommandStatus::Applied
    }

    /// The controlled family's members for a co-op interpreter when global 9
    /// is 0. A lot loaded with family number 0 holds the family numbered 0
    /// (0x428041 at 0x42827c..0x42830d). When the World keeps that family,
    /// `None` lets each reader look it up live (`family_zero_members`), as
    /// the solo arrival path (0x4f1c87..0x4f1cec) refills it; otherwise the
    /// family is empty, as on an unoccupied lot.
    fn coop_active_family(&self) -> Option<&'static [u32]> {
        (self.load.house != 0
            && self.load.family == 0
            && !self.world.families.iter().any(|f| f.id == 0))
        .then_some(&[][..])
    }

    /// Constructs a co-op [`Interpreter`] with `coop` attached, host camera
    /// rotation from `coop`, and `view_centre: None` (so local camera panning
    /// never leaks into shared simulation callbacks).
    fn coop_interpreter<'a>(
        &'a self,
        sounds: &'a RefCell<Vec<crate::SoundEvent>>,
        character_names: &'a RefCell<BTreeMap<u32, String>>,
        coop: &'a RefCell<CoopVmContext>,
    ) -> Interpreter<'a> {
        let host_rotation = coop.borrow().host_camera_rotation();
        Interpreter {
            sounds: Some(sounds),
            view_rotation: host_rotation,
            view_centre: None,
            character_names: Some(character_names),
            default_character_name: Some(&self.default_character_name),
            architecture_prices: Some(&self.architecture_prices),
            active_family: self.coop_active_family(),
            coop: Some(coop),
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        }
    }

    fn set_mode_with_coop(
        &mut self,
        mode: PanelMode,
        ctx: &mut CoopVmContext,
    ) -> Result<(), OrderError> {
        self.ready()?;
        let previous = self.mode();
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let coop_cell = RefCell::new(ctx.clone());
        let interpreter = self.coop_interpreter(&sounds, &character_names, &coop_cell);
        let mut world = self.world.clone();
        interpreter
            .set_mode(&mut world, mode)
            .map_err(OrderError::Refused)?;
        if previous != PanelMode::Live && mode == PanelMode::Live {
            interpreter
                .update_comeandsee(&mut world)
                .map_err(OrderError::Refused)?;
        }
        self.world = world;
        self.character_names = character_names.into_inner();
        *ctx = coop_cell.into_inner();
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_coop_pick(
        &mut self,
        issuer: PlayerId,
        sim_id: u16,
        target_id: u16,
        menu: u32,
        joining: bool,
        args: [i16; 4],
        ctx: &mut CoopVmContext,
    ) -> CoopCommandStatus {
        if let Err(err) = self.ready() {
            return CoopCommandStatus::Refused(err.to_string());
        }

        // 0. Refuse a pick that names an object parked off the lot.
        if let Some(status) = self.refuse_parked_pick(sim_id, target_id, joining, args) {
            return status;
        }

        // 1. Validate availability against a throwaway issuer-specific
        //    `pie_menu` probe (CoW World clone, zero side effects on shared
        //    state) so stale, unavailable, or forged picks and join offers are
        //    rejected cleanly and join offers retain their exact running flags.
        let matched_entry = {
            let mut probe_ctx = ctx.clone();
            probe_ctx.active_player_override = Some(issuer);
            let player_rotation = probe_ctx
                .session
                .players
                .get(&issuer)
                .map(|p| p.camera_rotation.quarter_turns())
                .unwrap_or_else(|| probe_ctx.host_camera_rotation());
            let probe_coop = RefCell::new(probe_ctx);
            let probe_sounds = RefCell::new(Vec::new());
            let probe_names = RefCell::new(self.character_names.clone());
            let probe_interp = Interpreter {
                sounds: Some(&probe_sounds),
                view_rotation: player_rotation,
                view_centre: None,
                character_names: Some(&probe_names),
                default_character_name: Some(&self.default_character_name),
                architecture_prices: Some(&self.architecture_prices),
                active_family: self.coop_active_family(),
                coop: Some(&probe_coop),
                ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
            };
            let mut throwaway_world = self.world.clone();
            let (probe_caller, probe_clicked) = if joining {
                let Ok(origin_sim) = u16::try_from(args[2]) else {
                    return CoopCommandStatus::Refused(format!(
                        "invalid join origin Sim ID {}",
                        args[2]
                    ));
                };
                if origin_sim == 0 {
                    return CoopCommandStatus::Refused("join action missing origin Sim ID".into());
                }
                (origin_sim, sim_id)
            } else {
                (sim_id, target_id)
            };
            let entries =
                match probe_interp.pie_menu(&mut throwaway_world, probe_caller, probe_clicked) {
                    Ok(entries) => entries,
                    Err(fault) => return CoopCommandStatus::Refused(fault.to_string()),
                };
            let want_join = if joining { 1 } else { 0 };
            entries.into_iter().find(|entry| {
                entry.action.caller == sim_id as i16
                    && entry.action.target == target_id as i16
                    && entry.action.table_index == menu as i32
                    && (entry.action.join != 0) == (want_join != 0)
                    && entry.action.args == args
            })
        };

        let Some(entry) = matched_entry else {
            return CoopCommandStatus::Refused(format!(
                "interaction (sim={sim_id}, target={target_id}, menu={menu}, joining={joining}) \
                 is not currently offered"
            ));
        };

        // 2. Stage `(mut world, coop_cell)` with `issuer` recorded as activity
        //    owner BEFORE running `interpreter.pick` so any `at_once` script
        //    observes the new owner. Commit ONLY on `Ok(Some(uid))` so a failed
        //    at-once check or full queue (`Ok(None)`) never leaks RNG draws,
        //    check-tree mutations, or phantom ownership into shared state.
        let target_lead = u16::try_from(entry.action.target).ok().unwrap_or(target_id);
        let mut staged_ctx = ctx.clone();
        staged_ctx.record_activity_owner(sim_id, issuer);
        staged_ctx.record_activity_owner(target_id, issuer);
        staged_ctx.record_activity_owner(target_lead, issuer);

        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let coop_cell = RefCell::new(staged_ctx);
        let interpreter = self.coop_interpreter(&sounds, &character_names, &coop_cell);
        let mut world = self.world.clone();
        match interpreter.pick(&mut world, sim_id, entry.action) {
            Ok(Some(uid)) => {
                self.world = world;
                self.character_names = character_names.into_inner();
                *ctx = coop_cell.into_inner();
                CoopCommandStatus::QueuedInteraction { uid: Some(uid) }
            }
            Ok(None) => CoopCommandStatus::QueuedInteraction { uid: None },
            Err(fault) => CoopCommandStatus::Refused(fault.to_string()),
        }
    }

    /// Refuses a [`Command::SimActionPick`] whose Sim, target or (for a join)
    /// origin Sim is an object parked off the lot at [`PARKED`]: a factory's
    /// or a removal's helper, or a person who is not on the lot. The lot
    /// never draws such an object, so no player can click it, and some of
    /// their menus fault when run that way (#458: a Scold whose stack object
    /// is 0, native error 0x34), which halts a strict co-op lot for every
    /// peer. The command came over the wire, so it is refused before its
    /// menu is even listed, the same on every peer.
    fn refuse_parked_pick(
        &self,
        sim_id: u16,
        target_id: u16,
        joining: bool,
        args: [i16; 4],
    ) -> Option<CoopCommandStatus> {
        let origin = joining
            .then(|| u16::try_from(args[2]).ok())
            .flatten()
            .map(|id| ("join origin Sim", id));
        [("Sim", sim_id), ("target", target_id)]
            .into_iter()
            .chain(origin)
            .find(|&(_, id)| {
                self.world
                    .objects
                    .get(&id)
                    .is_some_and(|object| object.position[..2] == PARKED)
            })
            .map(|(role, id)| {
                CoopCommandStatus::Refused(format!(
                    "{role} {id} is parked off the lot at [-16, -16], where no player can pick it"
                ))
            })
    }

    fn cancel_with_coop(
        &mut self,
        person: u16,
        uid: i32,
        ctx: &mut CoopVmContext,
    ) -> Result<bool, OrderError> {
        self.ready()?;
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let coop_cell = RefCell::new(ctx.clone());
        let interpreter = self.coop_interpreter(&sounds, &character_names, &coop_cell);
        let mut world = self.world.clone();
        let counts = interpreter
            .cancel(&mut world, person, uid)
            .map_err(OrderError::Refused)?;
        self.world = world;
        self.character_names = character_names.into_inner();
        *ctx = coop_cell.into_inner();
        Ok(counts)
    }

    /// Executes one [`BuyBuildEdit`] atomically on a staged `(World,
    /// CoopVmContext)` with co-op callbacks enabled and catalog `build_prices`,
    /// purging all detached objects before committing so live state is always
    /// cursor-free and snapshot-ready. Any refusal or cleanup error leaves
    /// `self` and `ctx` 100% untouched.
    fn execute_coop_buy_build(
        &mut self,
        edit: &BuyBuildEdit,
        ctx: &mut CoopVmContext,
    ) -> CoopCommandStatus {
        if let Err(err) = self.ready() {
            return CoopCommandStatus::Refused(err.to_string());
        }
        match edit {
            BuyBuildEdit::BuyObject { position, .. }
            | BuyBuildEdit::MoveObject { position, .. } => {
                let limit = i32::from(self.world.size).saturating_sub(1);
                let tx = position[0] >> 4;
                let ty = position[1] >> 4;
                if !(1..=2).contains(&position[2])
                    || tx <= 0
                    || tx >= limit
                    || ty <= 0
                    || ty >= limit
                {
                    return CoopCommandStatus::Refused(format!(
                        "Buy/Move target position {position:?} is out of lot placement bounds"
                    ));
                }
            }
            BuyBuildEdit::PlaceWall { x, y, level, .. }
            | BuyBuildEdit::RemoveWall { x, y, level }
            | BuyBuildEdit::SetFloorTile { x, y, level, .. }
            | BuyBuildEdit::SetWallpaper { x, y, level, .. } => {
                if !(1..=2).contains(level)
                    || *x < 0
                    || *y < 0
                    || *x >= self.world.size
                    || *y >= self.world.size
                {
                    return CoopCommandStatus::Refused(format!(
                        "Build edit tile ({x}, {y}) level {level} is out of lot bounds"
                    ));
                }
            }
            BuyBuildEdit::SetTerrainHeight { x, y, .. } => {
                if *x < 0 || *y < 0 || *x > self.world.size || *y > self.world.size {
                    return CoopCommandStatus::Refused(format!(
                        "Terrain edit vertex ({x}, {y}) is out of lot bounds"
                    ));
                }
            }
            BuyBuildEdit::SellObject { .. } => {}
        }
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let coop_cell = RefCell::new(ctx.clone());
        let interpreter = self.coop_interpreter(&sounds, &character_names, &coop_cell);
        let mut world = self.world.clone();
        let empty_keep = BTreeSet::new();

        let result: Result<(), String> = match edit {
            BuyBuildEdit::BuyObject {
                guid,
                position,
                facing,
                container,
            } => (|| {
                let target_facing = facing.rem_euclid(8);
                let snapped = snap_to_tile_centre([position[0], position[1]]);
                let mut cur = interpreter
                    .buy_start(&mut world, *guid, position[2], target_facing)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| "cannot start Buy cursor (insufficient funds)".to_string())?;
                if let Some(target_container) = *container {
                    cur.position = [snapped[0], snapped[1], position[2]];
                    cur.container = Some(target_container);
                }
                let valid = interpreter
                    .buy_move(
                        &mut world,
                        &mut cur,
                        [position[0], position[1]],
                        position[2],
                    )
                    .map_err(|f| f.to_string())?;
                if !valid || !cur.valid {
                    return Err("Buy placement does not fit or is unaffordable".into());
                }
                let actual_facing = world
                    .objects
                    .get(&cur.held)
                    .and_then(|o| o.data.get(DATA_FACING).copied())
                    .unwrap_or(0)
                    .rem_euclid(8);
                if actual_facing != target_facing {
                    return Err(format!(
                        "Buy placement facing drifted from requested {target_facing} to \
                         {actual_facing}"
                    ));
                }
                if cur.container != *container {
                    return Err(format!(
                        "Buy placement container {:?} did not match requested {:?}",
                        cur.container, container
                    ));
                }
                if cur.position != [snapped[0], snapped[1], position[2]] {
                    return Err(format!(
                        "Buy placement position {:?} did not match requested [{}, {}, {}]",
                        cur.position, snapped[0], snapped[1], position[2]
                    ));
                }
                let purchase = interpreter
                    .buy_commit_record(&mut world, &cur)
                    .map_err(|f| f.to_string())?;
                verify_committed_buy_placement(
                    &mut world,
                    cur.held,
                    &purchase,
                    [snapped[0], snapped[1], position[2]],
                    target_facing,
                    *container,
                    "Buy",
                )?;
                Ok(())
            })(),
            BuyBuildEdit::MoveObject {
                object_id,
                position,
                facing,
                container,
            } => (|| {
                let target_facing = facing.rem_euclid(8);
                let snapped = snap_to_tile_centre([position[0], position[1]]);
                let mut cur = interpreter
                    .buy_pick_up(&mut world, *object_id)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| format!("object {object_id} cannot be picked up"))?;
                interpreter
                    .buy_rotate(&mut world, &mut cur, target_facing)
                    .map_err(|f| f.to_string())?;
                let rotated_facing = world
                    .objects
                    .get(&cur.held)
                    .and_then(|o| o.data.get(DATA_FACING).copied())
                    .unwrap_or(0)
                    .rem_euclid(8);
                if rotated_facing != target_facing {
                    return Err(format!(
                        "object {object_id} cannot rotate to requested facing {target_facing}"
                    ));
                }
                if let Some(target_container) = *container {
                    cur.position = [snapped[0], snapped[1], position[2]];
                    cur.container = Some(target_container);
                } else {
                    cur.container = None;
                }
                let valid = interpreter
                    .buy_move(
                        &mut world,
                        &mut cur,
                        [position[0], position[1]],
                        position[2],
                    )
                    .map_err(|f| f.to_string())?;
                if !valid || !cur.valid {
                    return Err("moved object does not fit at target position".into());
                }
                let actual_facing = world
                    .objects
                    .get(&cur.held)
                    .and_then(|o| o.data.get(DATA_FACING).copied())
                    .unwrap_or(0)
                    .rem_euclid(8);
                if actual_facing != target_facing {
                    return Err(format!(
                        "Move placement facing drifted from requested {target_facing} to \
                         {actual_facing}"
                    ));
                }
                if cur.container != *container {
                    return Err(format!(
                        "Move placement container {:?} did not match requested {:?}",
                        cur.container, container
                    ));
                }
                if cur.position != [snapped[0], snapped[1], position[2]] {
                    return Err(format!(
                        "Move placement position {:?} did not match requested [{}, {}, {}]",
                        cur.position, snapped[0], snapped[1], position[2]
                    ));
                }
                let purchase = interpreter
                    .buy_commit_record(&mut world, &cur)
                    .map_err(|f| f.to_string())?;
                verify_committed_buy_placement(
                    &mut world,
                    cur.held,
                    &purchase,
                    [snapped[0], snapped[1], position[2]],
                    target_facing,
                    *container,
                    "Move",
                )?;
                Ok(())
            })(),
            BuyBuildEdit::SellObject { object_id } => (|| {
                let cur = interpreter
                    .buy_pick_up(&mut world, *object_id)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| format!("object {object_id} cannot be picked up to sell"))?;
                let sold = interpreter
                    .buy_sell(&mut world, &cur)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| format!("object {object_id} cannot be sold"))?;
                if let Some(purchase) = sold {
                    // Purge the detached sold instance immediately inside the
                    // staged transaction so `removal.rs` cleans `activity_owners`
                    // and live state stays 100% snapshot-ready.
                    interpreter
                        .buy_purge_detached(
                            &mut world,
                            std::slice::from_ref(&purchase),
                            &empty_keep,
                        )
                        .map_err(|f| f.to_string())?;
                }
                Ok(())
            })(),
            BuyBuildEdit::PlaceWall {
                x,
                y,
                level,
                style,
                pattern,
            } => (|| {
                // Only the 5 directly buildable styles may be requested;
                // internal derived styles (e.g. 22/23) are refused rather than
                // silently rewritten to Standard style 1.
                let wall_style = match *style {
                    1 => WallStyle::Standard,
                    2 => WallStyle::WhitePicket,
                    12 => WallStyle::PrivacyFence,
                    13 => WallStyle::WroughtIron,
                    14 => WallStyle::Monticello,
                    _ => return Err(format!("unsupported wall style {style}")),
                };
                if WallStyle::is_fence_style(wall_style.style_id())
                    && *pattern != 0
                    && *pattern != wall_style.default_pattern()
                {
                    return Err(format!(
                        "fence style {style} cannot take wallpaper pattern {pattern}"
                    ));
                }
                let wants_wallpaper = *pattern != 0 && *pattern != wall_style.default_pattern();
                if wants_wallpaper {
                    require_priced_wall_pattern(&ctx.build_prices, *pattern)?;
                }
                let plan = plan_wall_drag_with_catalog(
                    &world,
                    Some(self.catalog()),
                    [i32::from(*x), i32::from(*y)],
                    [i32::from(*x) + 1, i32::from(*y)],
                    *level,
                    wall_style,
                    WallDragMode::Build,
                    &ctx.build_prices,
                );
                if !plan.valid || !plan.affordable {
                    return Err("wall placement invalid or unaffordable".into());
                }
                let history = interpreter
                    .build_commit_wall(&mut world, &plan)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| "wall placement produced no change".to_string())?;
                interpreter
                    .buy_purge_detached(&mut world, history.detached_objects(), &empty_keep)
                    .map_err(|f| f.to_string())?;

                // If a non-default wallpaper pattern was requested on a
                // standard wall, require BOTH faces (`(tx, ty) WALL_NORTH` and
                // `(tx, ty - 1) WALL_SOUTH`) to be buildable and painted to
                // `*pattern` inside the same atomic transaction.
                if wants_wallpaper {
                    let (Ok(tx), Ok(ty)) = (u8::try_from(*x), u8::try_from(*y)) else {
                        return Err("wall tile out of range for wallpaper pattern".into());
                    };
                    let Some(north_y) = ty.checked_sub(1) else {
                        return Err("north wall at y = 0 has no opposite face to wallpaper".into());
                    };
                    if !is_buildable_tile(&world, usize::from(tx), usize::from(ty), *level)
                        || !is_buildable_tile(&world, usize::from(tx), usize::from(north_y), *level)
                    {
                        return Err(format!(
                            "cannot wallpaper both faces of north wall at ({tx}, {ty}) level \
                             {level}: adjacent tile is not buildable"
                        ));
                    }
                    let faces = [
                        WallFace {
                            tile: [tx, ty],
                            bit: WALL_NORTH,
                            side: 0,
                        },
                        WallFace {
                            tile: [tx, north_y],
                            bit: WALL_SOUTH,
                            side: 0,
                        },
                    ];
                    let wp_plan = plan_wallpaper_edit(
                        &world,
                        &faces,
                        *level,
                        *pattern,
                        WallpaperDragMode::Apply,
                        &ctx.build_prices,
                    );
                    if !wp_plan.valid || !wp_plan.affordable {
                        return Err(format!(
                            "wall pattern {pattern} invalid or unaffordable on new wall"
                        ));
                    }
                    let wp_hist = interpreter
                        .build_commit_wallpaper(&mut world, &wp_plan)
                        .map_err(|f| f.to_string())?
                        .ok_or_else(|| "wall pattern application produced no change".to_string())?;
                    interpreter
                        .buy_purge_detached(&mut world, wp_hist.detached_objects(), &empty_keep)
                        .map_err(|f| f.to_string())?;

                    // Verify both faces now hold the exact requested pattern.
                    let level_idx = usize::from(level.saturating_sub(1));
                    let Some(walls_arr) = world.arrays.get(&WALLS[level_idx]) else {
                        return Err("wall array missing after wallpaper commit".into());
                    };
                    let active = usize::try_from(world.size).unwrap_or(64);
                    let south_cell = ExpandedWall::get(
                        &walls_arr.data,
                        active,
                        usize::from(tx),
                        usize::from(ty),
                    );
                    let north_cell = ExpandedWall::get(
                        &walls_arr.data,
                        active,
                        usize::from(tx),
                        usize::from(north_y),
                    );
                    if south_cell.patterns[1] != *pattern || north_cell.patterns[3] != *pattern {
                        return Err(format!(
                            "wall pattern {pattern} did not apply to both faces of north wall at \
                             ({tx}, {ty})"
                        ));
                    }
                }
                Ok(())
            })(),
            BuyBuildEdit::RemoveWall { x, y, level } => (|| {
                let plan = plan_wall_drag_with_catalog(
                    &world,
                    Some(self.catalog()),
                    [i32::from(*x), i32::from(*y)],
                    [i32::from(*x) + 1, i32::from(*y)],
                    *level,
                    WallStyle::Standard,
                    WallDragMode::Demolish,
                    &ctx.build_prices,
                );
                if !plan.valid {
                    return Err("wall removal invalid".into());
                }
                if (1..=2).contains(level)
                    && let (Ok(tx), Ok(ty)) = (usize::try_from(*x), usize::try_from(*y))
                    && let Some(walls_arr) = world.arrays.get(&WALLS[usize::from(*level - 1)])
                {
                    let active = usize::try_from(world.size).unwrap_or(64);
                    let cell = ExpandedWall::get(&walls_arr.data, active, tx, ty);
                    require_priced_wall_pattern(&ctx.build_prices, cell.patterns[1])?;
                    if ty > 0 {
                        let north_cell = ExpandedWall::get(&walls_arr.data, active, tx, ty - 1);
                        if (north_cell.segments
                            & (crate::build::WALL_DESCENDING | crate::build::WALL_ASCENDING))
                            == 0
                        {
                            require_priced_wall_pattern(&ctx.build_prices, north_cell.patterns[3])?;
                        }
                    }
                }
                let history = interpreter
                    .build_commit_wall(&mut world, &plan)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| "wall removal produced no change".to_string())?;
                interpreter
                    .buy_purge_detached(&mut world, history.detached_objects(), &empty_keep)
                    .map_err(|f| f.to_string())?;
                Ok(())
            })(),
            BuyBuildEdit::SetFloorTile {
                x,
                y,
                level,
                pattern,
            } => (|| {
                if *pattern != 0 {
                    require_priced_floor(&ctx.build_prices, *pattern)?;
                }
                if (1..=2).contains(level)
                    && let (Ok(tx), Ok(ty)) = (usize::try_from(*x), usize::try_from(*y))
                    && tx < 64
                    && ty < 64
                    && let Some(walls_arr) = world.arrays.get(&WALLS[usize::from(*level - 1)])
                {
                    let segs = walls_arr
                        .data
                        .get((tx * 64 + ty) * 14)
                        .copied()
                        .unwrap_or(0);
                    if (segs & (WALL_DESCENDING | WALL_ASCENDING)) != 0 {
                        return Err(
                            "co-op SetFloorTile does not support split diagonal tiles".into()
                        );
                    }
                }
                let mode = if *pattern == 0 {
                    FloorDragMode::Remove
                } else {
                    FloorDragMode::Lay
                };
                let tile = [i32::from(*x), i32::from(*y)];
                let plan = plan_floor_edit(
                    &world,
                    tile,
                    tile,
                    *level,
                    *pattern,
                    mode,
                    &ctx.build_prices,
                    None,
                );
                if !plan.wall_changes.is_empty() {
                    return Err("co-op SetFloorTile does not support split diagonal tiles".into());
                }
                if !plan.valid || !plan.affordable {
                    return Err("floor edit invalid or unaffordable".into());
                }
                if mode.is_remove() {
                    for &(_idx, before_floor, _after_floor) in &plan.floor_changes {
                        require_priced_floor(&ctx.build_prices, before_floor)?;
                    }
                    for &(_idx, before_wall, after_wall) in &plan.wall_changes {
                        let old_h0 = u16::from_le_bytes([before_wall[2], before_wall[3]]);
                        let new_h0 = u16::from_le_bytes([after_wall[2], after_wall[3]]);
                        if old_h0 != new_h0 {
                            require_priced_floor(&ctx.build_prices, old_h0)?;
                        }
                        let old_h1 = u16::from_le_bytes([before_wall[6], before_wall[7]]);
                        let new_h1 = u16::from_le_bytes([after_wall[6], after_wall[7]]);
                        if old_h1 != new_h1 {
                            require_priced_floor(&ctx.build_prices, old_h1)?;
                        }
                    }
                }
                let history = interpreter
                    .build_commit_floor(&mut world, &plan)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| "floor edit produced no change".to_string())?;
                interpreter
                    .buy_purge_detached(&mut world, history.detached_objects(), &empty_keep)
                    .map_err(|f| f.to_string())?;
                Ok(())
            })(),
            BuyBuildEdit::SetWallpaper {
                x,
                y,
                level,
                side,
                pattern,
            } => (|| {
                let (Ok(tx), Ok(ty)) = (u8::try_from(*x), u8::try_from(*y)) else {
                    return Err("wallpaper tile out of range".into());
                };
                let (bit, pattern_idx) = match *side {
                    0 => (WALL_NORTH, 1usize),
                    1 => (WALL_EAST, 2usize),
                    2 => (WALL_SOUTH, 3usize),
                    3 => (WALL_WEST, 0usize),
                    _ => return Err(format!("invalid wallpaper side {side} (expected 0..=3)")),
                };
                if *pattern != 0 {
                    require_priced_wall_pattern(&ctx.build_prices, *pattern)?;
                }
                let face = WallFace {
                    tile: [tx, ty],
                    bit,
                    side: 0,
                };
                let mode = if *pattern == 0 {
                    WallpaperDragMode::Strip
                } else {
                    WallpaperDragMode::Apply
                };
                let plan =
                    plan_wallpaper_edit(&world, &[face], *level, *pattern, mode, &ctx.build_prices);
                if !plan.valid || !plan.affordable {
                    return Err("wallpaper edit invalid or unaffordable".into());
                }
                if mode.is_strip()
                    && (1..=2).contains(level)
                    && let Some(walls_arr) = world.arrays.get(&WALLS[usize::from(*level - 1)])
                {
                    let cell = ExpandedWall::get(
                        &walls_arr.data,
                        usize::try_from(world.size).unwrap_or(64),
                        usize::from(tx),
                        usize::from(ty),
                    );
                    require_priced_wall_pattern(&ctx.build_prices, cell.patterns[pattern_idx])?;
                }
                let history = interpreter
                    .build_commit_wallpaper(&mut world, &plan)
                    .map_err(|f| f.to_string())?
                    .ok_or_else(|| "wallpaper edit produced no change".to_string())?;
                interpreter
                    .buy_purge_detached(&mut world, history.detached_objects(), &empty_keep)
                    .map_err(|f| f.to_string())?;
                Ok(())
            })(),
            BuyBuildEdit::SetTerrainHeight { .. } => {
                Err("terrain height editing is not yet ported".to_string())
            }
        };

        match result {
            Ok(()) => {
                self.world = world;
                self.character_names = character_names.into_inner();
                *ctx = coop_cell.into_inner();
                CoopCommandStatus::BuyBuildApplied
            }
            Err(msg) => CoopCommandStatus::Refused(msg),
        }
    }

    fn sanitize_session_selections(&self, session: &mut SessionState) {
        for player in session.players.values_mut() {
            if let Some(sim_id) = player.selected_sim
                && !self
                    .world
                    .objects
                    .get(&sim_id)
                    .is_some_and(|o| o.person.is_some())
            {
                player.selected_sim = None;
            }
        }
    }

    fn enforce_emergency_live_mode(&self, session: &mut SessionState) {
        self.enforce_emergency_live_mode_if(self.has_active_emergency(), session);
    }

    fn enforce_emergency_live_mode_if(&self, emergency: bool, session: &mut SessionState) {
        if emergency {
            for player in session.players.values_mut() {
                if matches!(player.mode, PlayerMode::Buy | PlayerMode::Build) {
                    player.mode = PlayerMode::Live;
                }
            }
        }
    }

    fn sync_world_from_session(
        &mut self,
        ctx: &mut CoopVmContext,
        apply_speed: bool,
    ) -> Result<(), OrderError> {
        sync_session_globals(&mut self.world, &ctx.session);
        if apply_speed {
            self.world
                .set_speed(i32::from(ctx.session.time.speed.value()));
        }
        self.set_view_rotation(ctx.host_camera_rotation());

        let target_mode = player_mode_to_panel_mode(ctx.session.effective_mode());
        if self.mode() != target_mode {
            self.set_mode_with_coop(target_mode, ctx)?;
        }
        sync_pause_global(&mut self.world, ctx.session.is_paused());
        self.sync_host_plumbob_with_coop(ctx)?;
        Ok(())
    }

    /// Best-effort variant used inside `execute_coop_batch` after commands or a
    /// simulation tick have already committed so a callback fault (such as an
    /// occupied plumbob indicator slot) can never abort before `current_tick`
    /// advances to `batch.tick`.
    fn sync_world_from_session_best_effort(&mut self, ctx: &mut CoopVmContext, apply_speed: bool) {
        sync_session_globals(&mut self.world, &ctx.session);
        if apply_speed {
            self.world
                .set_speed(i32::from(ctx.session.time.speed.value()));
        }
        self.set_view_rotation(ctx.host_camera_rotation());

        let target_mode = player_mode_to_panel_mode(ctx.session.effective_mode());
        if self.mode() != target_mode
            && self.set_mode_with_coop(target_mode, ctx).is_err()
            && target_mode == PanelMode::Live
            && let Some(slot) = self.world.globals.get_mut(19)
        {
            *slot = 0;
        }
        sync_pause_global(&mut self.world, ctx.session.is_paused());
        if self.sync_host_plumbob_with_coop(ctx).is_err()
            && let Some(slot) = self.world.globals.get_mut(GLOBAL_SELECTED)
        {
            *slot = ctx
                .session
                .players
                .get(&ctx.session.host_id)
                .and_then(|p| p.selected_sim)
                .map_or(0, |id| id as i16);
        }
    }

    fn sync_host_plumbob_with_coop(&mut self, ctx: &mut CoopVmContext) -> Result<(), OrderError> {
        let host_selected = ctx
            .session
            .players
            .get(&ctx.session.host_id)
            .and_then(|p| p.selected_sim);
        if self.world.selected() == host_selected {
            if let Some(slot) = self.world.globals.get_mut(GLOBAL_SELECTED) {
                *slot = host_selected.map_or(0, |id| id as i16);
            }
            return Ok(());
        }
        self.ready()?;
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let coop_cell = RefCell::new(ctx.clone());
        let interpreter = self.coop_interpreter(&sounds, &character_names, &coop_cell);
        let mut world = self.world.clone();
        interpreter
            .select(&mut world, host_selected)
            .map_err(OrderError::Refused)?;
        interpreter.refresh_family_panel(&mut world);
        self.world = world;
        self.character_names = character_names.into_inner();
        *ctx = coop_cell.into_inner();
        Ok(())
    }

    /// Runs a throwaway per-player pie-menu availability check for `player`'s
    /// currently selected Sim on `target` (`docs/vision.md` lines 174–176).
    ///
    /// Takes `&self`, running all check trees against a throwaway CoW clone of
    /// [`World`] with `player`'s selected Sim and `camera_rotation` so random
    /// draws and scratch mutations never touch the shared simulation.
    pub fn coop_pie_menu(&self, player: PlayerId, target: u16) -> Result<Menu, OrderError> {
        let ctx = self.coop.as_ref().ok_or_else(|| {
            OrderError::Refused(crate::Fault {
                object: target,
                at: None,
                trap: crate::Trap::invalid("co-op context is not attached".into()),
            })
        })?;
        let sim_id = ctx
            .session
            .players
            .get(&player)
            .and_then(|p| p.selected_sim)
            .ok_or_else(|| {
                OrderError::Refused(crate::Fault {
                    object: target,
                    at: None,
                    trap: crate::Trap::invalid(format!("{player} has no selected Sim")),
                })
            })?;
        self.coop_pie_menu_for_sim(player, sim_id, target)
    }

    /// Runs a throwaway per-player pie-menu availability check for `sim_id` on
    /// `target` under `player`'s co-op context (`&self`: never mutates the
    /// shared simulation).
    pub fn coop_pie_menu_for_sim(
        &self,
        player: PlayerId,
        sim_id: u16,
        target: u16,
    ) -> Result<Menu, OrderError> {
        self.ready()?;
        let ctx = self.coop.as_ref().ok_or_else(|| {
            OrderError::Refused(crate::Fault {
                object: sim_id,
                at: None,
                trap: crate::Trap::invalid("co-op context is not attached".into()),
            })
        })?;
        let mut probe_ctx = ctx.clone();
        probe_ctx.active_player_override = Some(player);
        let player_rotation = probe_ctx
            .session
            .players
            .get(&player)
            .map(|p| p.camera_rotation.quarter_turns())
            .unwrap_or_else(|| probe_ctx.host_camera_rotation());
        let coop_cell = RefCell::new(probe_ctx);
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let interpreter = Interpreter {
            sounds: Some(&sounds),
            view_rotation: player_rotation,
            view_centre: None,
            character_names: Some(&character_names),
            default_character_name: Some(&self.default_character_name),
            architecture_prices: Some(&self.architecture_prices),
            active_family: self.coop_active_family(),
            coop: Some(&coop_cell),
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut throwaway_world = self.world.clone();
        let entries = interpreter
            .pie_menu(&mut throwaway_world, sim_id, target)
            .map_err(OrderError::Refused)?;
        Ok(Menu {
            entries,
            sounds: sounds.into_inner(),
        })
    }

    /// The prompt of the dialog that does not stop the game `caller` shows
    /// in co-op, if it still shows `operands` ([`NonModalPrompts`]): what
    /// [`Command::AnswerNonModalPrompt`] names. None outside co-op.
    pub fn coop_non_modal_prompt(&self, caller: u16, operands: [u8; 8]) -> Option<u64> {
        self.coop
            .as_ref()?
            .non_modal_prompts
            .prompt(caller, operands)
    }

    /// Computes a deterministic 32-byte SHA-256 hash covering `World` (format
    /// 32 + format-8 auxiliary tables) and all `Lot`/co-op continuation inputs
    /// (`frames`, `portrait_anchor`, `build_prices`, `answers`, `replay_view`,
    /// `frozen_dialog`, `play_mode`, `play.fresh`, `activity_owners`).
    ///
    /// Pass this digest to `sims_net::LockstepNode::report_local_tick` and
    /// `sims_net::LockstepNode::send_snapshot` so periodic drift detection and
    /// snapshot verification match [`Self::coop_state_fingerprint`] bit-for-bit.
    pub fn coop_world_hash(&self) -> [u8; 32] {
        let w = &self.world;
        let effective_view_rotation = self
            .coop
            .as_ref()
            .map_or(self.view_rotation, CoopVmContext::host_camera_rotation);
        let frozen_dialog_digest = self
            .coop
            .as_ref()
            .and_then(|c| c.frozen_dialog.as_ref())
            .map(FrozenDialogTick::digest);
        let tail = CoopWorldFingerprintTail {
            world_hash: w.hash(),
            ticks: self.ticks,
            view_rotation: effective_view_rotation,
            answered: self.answered,
            asking: self.asking.as_ref().map(|a| (a.shown.tick, a.shown.object)),
            asking_special_panel: self
                .asking_special_panel
                .as_ref()
                .map(|a| (a.shown.tick, &a.shown.request)),
            special_panels: &self.special_panels,
            special_panel_responses: &self.special_panel_responses,
            answers: &self.player,
            replay_view_rotation: self.replay_view.map(|(rot, _)| rot),
            frames: self.coop.as_ref().map_or(&self.frames, |c| &c.frames),
            portrait_anchor: self.coop.as_ref().and_then(|c| c.portrait_anchor),
            build_prices: self.coop.as_ref().map(|c| &c.build_prices),
            play_mode: self.coop.as_ref().is_some_and(|c| c.play_mode),
            play_fresh: &self.play.fresh,
            last_dialog_text: &self.last_dialog_text,
            character_names: &self.character_names,
            generated_portrait_2002: &w.generated_portrait_2002,
            made_portrait_head: &w.made_portrait_head,
            ambiguous_portraits: &w.ambiguous_portraits,
            loaded_indexed_skeletons: &w.loaded_indexed_skeletons,
            loaded_indexed_suits: &w.loaded_indexed_suits,
            loaded_indexed_suit_bones: &w.loaded_indexed_suit_bones,
            made_outfits: &w.made_outfits,
            person_outfits: &w.person_outfits,
            scratch_ptr_set: w.scratch_ptrs.serialize_bit(sims_sim::SCRATCH_PTR_SET),
            scratch_ptr_set_to_next: w
                .scratch_ptrs
                .serialize_bit(sims_sim::SCRATCH_PTR_SET_TO_NEXT),
            scratch_ptr_expression: w
                .scratch_ptrs
                .serialize_bit(sims_sim::SCRATCH_PTR_EXPRESSION),
            scratch_ptr_arg_slot: w.scratch_ptrs.serialize_bit(sims_sim::SCRATCH_PTR_ARG_SLOT),
            runtime_added_suits: &w.runtime_added_suits,
            suit_scan_cache: &w.suit_scan_cache,
            family_flags: &w.family_flags,
            activity_owners: self.coop.as_ref().map(|c| &c.activity_owners),
            next_dialog_id: self.coop.as_ref().map(|c| c.next_dialog_id),
            active_dialog: self.coop.as_ref().and_then(|c| c.active_dialog),
            active_special_panel: self
                .coop
                .as_ref()
                .and_then(|c| c.active_special_panel.as_ref().map(|(id, s)| (*id, s))),
            frozen_dialog_digest,
            pending_speed_sync: self.coop.as_ref().is_some_and(|c| c.pending_speed_sync),
            indicator_queues: &w.indicator_queues,
            highest_freed: w.highest_freed,
            // Each record's own, whatever removals left since the prune.
            dialog_texts: w.dialogs.aligned_texts(),
            non_modal_prompts: self.coop.as_ref().map(|c| &c.non_modal_prompts),
            loaded_indexed_suit_catalogs: &w.loaded_indexed_suit_catalogs,
            person_outfit_meta: w
                .person_outfits
                .iter()
                .map(|(&id, outfit)| (id, outfit.meta()))
                .collect(),
            animator_offsets: w
                .animators
                .iter()
                .filter(|(_, a)| a.offset != [sims_core::F32::ZERO; 3])
                .map(|(&id, a)| (id, a.offset))
                .collect(),
            deferred_joiners: self.deferred_joiners.as_ref(),
        };
        let mut hasher = Sha256::new();
        hasher.update(COOP_WORLD_HASH_DOMAIN);
        sims_sim::hash_postcard(&tail, &mut hasher);
        hasher.finalize().into()
    }

    /// Computes the combined [`StateFingerprint`] matching
    /// `session.combined_fingerprint(self.coop_world_hash())`.
    pub fn coop_state_fingerprint(&self, session: &SessionState) -> StateFingerprint {
        session.combined_fingerprint(self.coop_world_hash())
    }

    /// Encodes a deterministic co-op snapshot payload (`Saved` bytes + co-op VM
    /// metadata) suitable for `sims_net::LockstepNode::send_snapshot` (mid-game
    /// join and drift resync).
    pub fn coop_snapshot_bytes(&self) -> Result<Vec<u8>, SaveError> {
        let saved_bytes = self.save_for_coop()?.encode();
        let meta = match self.coop.as_ref() {
            Some(ctx) => CoopSnapshotMeta {
                activity_owners: ctx.activity_owners.clone(),
                next_dialog_id: ctx.next_dialog_id,
                active_dialog: ctx.active_dialog,
                active_special_panel: ctx.active_special_panel.clone(),
                frozen_dialog: ctx.frozen_dialog.clone(),
                pending_speed_sync: ctx.pending_speed_sync,
                frames: ctx.frames.clone(),
                portrait_anchor: ctx.portrait_anchor,
                build_prices: ctx.build_prices.clone(),
                play_mode: ctx.play_mode,
            },
            None => CoopSnapshotMeta {
                activity_owners: BTreeMap::new(),
                next_dialog_id: 1,
                active_dialog: None,
                active_special_panel: None,
                frozen_dialog: None,
                pending_speed_sync: false,
                frames: self.frames.clone(),
                portrait_anchor: None,
                build_prices: self.default_coop_build_prices(),
                play_mode: false,
            },
        };
        let envelope = CoopSnapshotEnvelope { saved_bytes, meta };
        let body = postcard::to_allocvec(&envelope)
            .map_err(|e| SaveError::Format(format!("encoding co-op snapshot: {e}")))?;
        let mut out = Vec::with_capacity(8 + body.len());
        out.extend_from_slice(COOP_SNAPSHOT_MAGIC);
        out.extend_from_slice(&COOP_SNAPSHOT_VERSION.to_le_bytes());
        out.extend_from_slice(&body);
        // The non-modal prompt table follows the envelope, so a snapshot
        // written before it had one still decodes (the table is then
        // rebuilt from the shown records).
        if let Some(ctx) = self.coop.as_ref() {
            let prompts = postcard::to_allocvec(&ctx.non_modal_prompts)
                .map_err(|e| SaveError::Format(format!("encoding co-op snapshot: {e}")))?;
            out.extend_from_slice(&prompts);
        }
        Ok(out)
    }

    /// Restores a co-op snapshot emitted via `NodeEvent::ApplySnapshot`
    /// (`redb_bytes` + `session`) onto this lot transactionally: if decoding,
    /// metadata validation, or mid-dialog re-probing fails, `self` is restored
    /// to its previous state unchanged.
    ///
    /// Accepts both [`Self::coop_snapshot_bytes`] envelopes and plain
    /// [`Saved::encode`] bytes (when `session.open_dialogs` is empty).
    pub fn restore_coop_snapshot(
        &mut self,
        bytes: &[u8],
        session: SessionState,
    ) -> Result<(), SaveError> {
        self.restore_coop_snapshot_inner(bytes, session, None)
    }

    /// Transactionally restores a co-op snapshot AND verifies that the
    /// resulting [`StateFingerprint`] matches `expected_fingerprint`, rolling
    /// back `self` unchanged if verification fails.
    pub fn restore_coop_snapshot_verified(
        &mut self,
        bytes: &[u8],
        session: SessionState,
        expected_fingerprint: StateFingerprint,
    ) -> Result<(), SaveError> {
        self.restore_coop_snapshot_inner(bytes, session, Some(expected_fingerprint))
    }

    /// Why this lot can't be forked warm ([`Lot::fork_coop`]) now, if it
    /// can't. A warm fork is an in-memory save, which keeps neither what
    /// the lot waits on nor a Buy or Build cursor, so it needs a co-op lot
    /// that is not halted, waits on no dialog or special panel (neither the
    /// lot nor its context: a dialog answered while paused still holds the
    /// interrupted tick until it runs), and has no active cursor.
    pub fn coop_fork_blocker(&self) -> Option<&'static str> {
        let Some(ctx) = self.coop.as_ref() else {
            return Some("co-op is not attached");
        };
        if self.halted {
            Some("the lot is halted")
        } else if self.has_pending_dialog()
            || ctx.active_dialog.is_some()
            || ctx.active_special_panel.is_some()
            || ctx.frozen_dialog.is_some()
            || !ctx.session.open_dialogs.is_empty()
        {
            Some("the lot waits on a dialog or special panel")
        } else if self.active_buy_cursor.is_some() || self.active_wall_cursor.is_some() {
            Some("a Buy or Build cursor is active")
        } else {
            None
        }
    }

    /// A warm fork of this co-op lot: its in-memory save and a clone of its
    /// co-op context, for [`Lot::restore_coop_fork`]. Refused for the
    /// reasons [`Lot::coop_fork_blocker`] gives.
    pub fn fork_coop(&self) -> Result<CoopFork, SaveError> {
        if let Some(why) = self.coop_fork_blocker() {
            return Err(SaveError::Format(format!("a co-op fork is refused: {why}")));
        }
        Ok(CoopFork {
            saved: self.save_for_coop()?,
            ctx: self.coop.clone().expect("co-op is attached"),
        })
    }

    /// Goes on from `fork`, taken from a co-op lot loaded from the same
    /// install and house, which then steps exactly as the lot it came from.
    ///
    /// Unlike [`Lot::attach_coop_context`], nothing in the context is
    /// applied to the world again (the session's requested speed, its
    /// selections), so a lot at the idle speed its residents left it at
    /// stays there. Unlike [`Lot::restore_coop_snapshot`], nothing is
    /// encoded. As with any restore, Buy and Build undo history is not
    /// carried.
    pub fn restore_coop_fork(&mut self, fork: CoopFork) -> Result<(), SaveError> {
        let CoopFork { saved, ctx } = fork;
        if saved
            .world
            .globals
            .get(GLOBAL_TUTORIAL)
            .copied()
            .unwrap_or(0)
            != 0
        {
            return Err(SaveError::Format(
                "tutorial lots are single-player only and cannot be restored in co-op mode".into(),
            ));
        }
        self.restore(saved)?;
        self.disable_coop_tutorial_and_help();
        self.wait_for_answers();
        self.frames = ctx.frames.clone();
        self.view_rotation = ctx.host_camera_rotation();
        self.coop = Some(ctx);
        Ok(())
    }

    fn restore_coop_snapshot_inner(
        &mut self,
        bytes: &[u8],
        session: SessionState,
        expected_fingerprint: Option<StateFingerprint>,
    ) -> Result<(), SaveError> {
        // 1. Validate envelope, `Saved` payload, and dialog consistency BEFORE
        //    mutating `self`.
        let (saved_bytes, meta, non_modal_prompts) = if bytes.starts_with(COOP_SNAPSHOT_MAGIC) {
            let Some((header, body)) = bytes.split_first_chunk::<8>() else {
                return Err(SaveError::Format("truncated co-op snapshot header".into()));
            };
            let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
            if version != COOP_SNAPSHOT_VERSION {
                return Err(SaveError::Format(format!(
                    "unsupported co-op snapshot version {version}, expected {COOP_SNAPSHOT_VERSION}"
                )));
            }
            let (env, rest): (CoopSnapshotEnvelope, _) =
                postcard::take_from_bytes(body).map_err(|e| SaveError::Format(e.to_string()))?;
            let non_modal_prompts = if rest.is_empty() {
                None
            } else {
                let (prompts, rest): (NonModalPrompts, _) = postcard::take_from_bytes(rest)
                    .map_err(|e| SaveError::Format(e.to_string()))?;
                if !rest.is_empty() {
                    return Err(SaveError::Format(format!(
                        "unexpected {} trailing bytes in co-op snapshot",
                        rest.len()
                    )));
                }
                Some(prompts)
            };
            (env.saved_bytes, env.meta, non_modal_prompts)
        } else {
            if !session.open_dialogs.is_empty() {
                return Err(SaveError::Format(
                    "raw Saved snapshot lacks co-op dialog metadata required by open session \
                     dialogs"
                        .into(),
                ));
            }
            (
                bytes.to_vec(),
                CoopSnapshotMeta {
                    activity_owners: BTreeMap::new(),
                    next_dialog_id: 1,
                    active_dialog: None,
                    active_special_panel: None,
                    frozen_dialog: None,
                    pending_speed_sync: false,
                    frames: Frames::default(),
                    portrait_anchor: None,
                    build_prices: self.default_coop_build_prices(),
                    play_mode: false,
                },
                None,
            )
        };

        if meta.active_dialog.is_some() && meta.active_special_panel.is_some() {
            return Err(SaveError::Format(
                "co-op snapshot cannot have both active_dialog and active_special_panel".into(),
            ));
        }
        let meta_active_id = meta
            .active_dialog
            .or_else(|| meta.active_special_panel.as_ref().map(|(id, _)| *id));
        if !session.open_dialogs.is_empty() {
            let Some(active_id) = meta_active_id else {
                return Err(SaveError::Format(
                    "co-op snapshot has open session dialogs without active dialog/panel metadata"
                        .into(),
                ));
            };
            if !session.open_dialogs.contains_key(&active_id) {
                return Err(SaveError::Format(format!(
                    "co-op snapshot active dialog {active_id} missing from session.open_dialogs"
                )));
            }
        } else if meta_active_id.is_some() {
            return Err(SaveError::Format(
                "co-op snapshot has active dialog/panel metadata while session.open_dialogs is \
                 empty"
                    .into(),
            ));
        }

        let saved = Saved::decode(&saved_bytes)?;

        // 2. Capture rollback checkpoint of all mutable `Lot` fields so any
        //    later failure (including mid-dialog re-probe or fingerprint
        //    mismatch) leaves `self` completely intact.
        let backup_world = self.world.clone();
        let backup_ticks = self.ticks;
        let backup_start = self.start;
        let backup_player = self.player.clone();
        let backup_frames = self.frames.clone();
        let backup_play = self.play.clone();
        let backup_asks = self.asks;
        let backup_view_rotation = self.view_rotation;
        let backup_view_centre = self.view_centre;
        let backup_replay_view = self.replay_view;
        let backup_last_dialog_text = self.last_dialog_text.clone();
        let backup_character_names = self.character_names.clone();
        let backup_lot_name = self.lot_name.clone();
        let backup_lot_description = self.lot_description.clone();
        let backup_halted = self.halted;
        let backup_asking = self.asking.clone();
        let backup_asking_special_panel = self.asking_special_panel.clone();
        let backup_special_panels = self.special_panels.clone();
        let backup_special_panel_responses = self.special_panel_responses.clone();
        let backup_answered = self.answered;
        let backup_answered_emergency = self.answered_emergency;
        let backup_buy_undo = self.buy_undo.clone();
        let backup_buy_redo = self.buy_redo.clone();
        let backup_buy_orphans = self.buy_orphans.clone();
        let backup_active_buy_cursor = self.active_buy_cursor.clone();
        let backup_build_undo = self.build_undo.clone();
        let backup_build_redo = self.build_redo.clone();
        let backup_undo_order = self.undo_order.clone();
        let backup_redo_order = self.redo_order.clone();
        let backup_active_wall_cursor = self.active_wall_cursor.clone();
        let backup_neighborhood_origin = self.neighborhood_origin.clone();
        let backup_coop = self.coop.clone();
        let backup_deferred_offline_sync = self.deferred_offline_sync;
        let backup_deferred_joiners = self.deferred_joiners.clone();

        let apply_result: Result<(), SaveError> = (|| {
            self.restore_inner(saved, false)?;
            if self
                .world
                .globals
                .get(GLOBAL_TUTORIAL)
                .copied()
                .unwrap_or(0)
                != 0
            {
                return Err(SaveError::Format(
                    "tutorial lots are single-player only and cannot be restored in co-op mode"
                        .into(),
                ));
            }
            self.disable_coop_tutorial_and_help();
            self.wait_for_answers();
            self.frames = meta.frames.clone();

            let probe_frozen = meta.frozen_dialog.clone();
            let probe_session = probe_frozen
                .as_ref()
                .map(|f| f.session.clone())
                .unwrap_or_else(|| session.clone());
            let probe_owners = probe_frozen
                .as_ref()
                .map(|f| f.activity_owners.clone())
                .unwrap_or_else(|| meta.activity_owners.clone());

            let mut ctx = CoopVmContext::new(probe_session);
            ctx.activity_owners = probe_owners;
            ctx.next_dialog_id = meta.next_dialog_id.max(1);
            ctx.active_dialog = meta.active_dialog;
            ctx.active_special_panel = meta.active_special_panel.clone();
            ctx.frozen_dialog = meta.frozen_dialog;
            ctx.pending_speed_sync = meta.pending_speed_sync;
            ctx.frames = meta.frames;
            ctx.portrait_anchor = meta.portrait_anchor;
            ctx.build_prices = meta.build_prices;
            ctx.play_mode = meta.play_mode;
            ctx.non_modal_prompts = non_modal_prompts.clone().unwrap_or_else(|| {
                let mut prompts = NonModalPrompts::default();
                prompts.sync(&self.non_modal_dialogs());
                prompts
            });
            self.deferred_offline_sync = None;
            self.coop = Some(ctx);

            // If the snapshot was captured while a blocking dialog or special
            // panel was awaiting an answer (`Saved` intentionally stores the
            // pre-tick world without `Lot::asking` / `Lot::asking_special_panel`),
            // re-run the tick probe using the exact frozen
            // `(session, activity_owners, free_will)` so `self.asking` /
            // `self.asking_special_panel` and `self.replay_view` match the host
            // identically.
            if (meta.active_dialog.is_some() || meta.active_special_panel.is_some())
                && !self.has_pending_dialog()
                && !self.answered
            {
                if let Some(frozen) = probe_frozen.as_ref()
                    && let Some(slot) = self.world.globals.get_mut(GLOBAL_FREE_WILL)
                {
                    *slot = i16::from(frozen.free_will);
                }
                match self.step_in(meta.play_mode) {
                    Err(StepError::Asking { .. }) => {
                        if meta.active_dialog.is_some() && self.asking.is_none() {
                            return Err(SaveError::Format(
                                "co-op snapshot expected an ordinary blocking dialog on restore, \
                                 but tick asked for a different prompt"
                                    .into(),
                            ));
                        }
                        if let Some((_, expected_shown)) = meta.active_special_panel.as_ref()
                            && self.asking_special_panel.as_ref().map(|a| &a.shown)
                                != Some(expected_shown)
                        {
                            return Err(SaveError::Format(format!(
                                "co-op snapshot expected special panel {expected_shown:?} on \
                                 restore, but tick asked {:?}",
                                self.asking_special_panel.as_ref().map(|a| &a.shown)
                            )));
                        }
                    }
                    Ok(_) => {
                        return Err(SaveError::Format(
                            "co-op snapshot expected an open blocking dialog/panel on restore, \
                             but tick completed without asking"
                                .into(),
                        ));
                    }
                    Err(err) => {
                        return Err(SaveError::Format(format!(
                            "replaying open co-op blocking dialog/panel failed: {err}"
                        )));
                    }
                }
            }
            if (self.answered || self.replay_view.is_some()) && self.world.fires.is_empty() {
                self.probe_answered_emergency(meta.play_mode);
            }

            if let Some(ctx) = self.coop.as_mut() {
                ctx.activity_owners = meta.activity_owners;
                ctx.session = session;
                self.view_rotation = ctx.host_camera_rotation();
            }

            if let Some(expected) = expected_fingerprint {
                let actual = self
                    .coop_state_fingerprint(&self.coop.as_ref().expect("coop installed").session);
                if actual != expected {
                    return Err(SaveError::Format(format!(
                        "restored co-op snapshot fingerprint {actual:?} did not match expected \
                         {expected:?}"
                    )));
                }
            }
            Ok(())
        })();

        if let Err(err) = apply_result {
            self.world = backup_world;
            self.ticks = backup_ticks;
            self.start = backup_start;
            self.player = backup_player;
            self.frames = backup_frames;
            self.play = backup_play;
            self.asks = backup_asks;
            self.view_rotation = backup_view_rotation;
            self.view_centre = backup_view_centre;
            self.replay_view = backup_replay_view;
            self.last_dialog_text = backup_last_dialog_text;
            self.character_names = backup_character_names;
            self.lot_name = backup_lot_name;
            self.lot_description = backup_lot_description;
            self.halted = backup_halted;
            self.asking = backup_asking;
            self.asking_special_panel = backup_asking_special_panel;
            self.special_panels = backup_special_panels;
            self.special_panel_responses = backup_special_panel_responses;
            self.answered = backup_answered;
            self.answered_emergency = backup_answered_emergency;
            self.buy_undo = backup_buy_undo;
            self.buy_redo = backup_buy_redo;
            self.buy_orphans = backup_buy_orphans;
            self.active_buy_cursor = backup_active_buy_cursor;
            self.build_undo = backup_build_undo;
            self.build_redo = backup_build_redo;
            self.undo_order = backup_undo_order;
            self.redo_order = backup_redo_order;
            self.active_wall_cursor = backup_active_wall_cursor;
            self.neighborhood_origin = backup_neighborhood_origin;
            self.coop = backup_coop;
            self.deferred_offline_sync = backup_deferred_offline_sync;
            self.deferred_joiners = backup_deferred_joiners;
            return Err(err);
        }

        Ok(())
    }
}

fn require_priced_floor(prices: &BuildPrices, floor_id: u16) -> Result<(), String> {
    if floor_id == 0 || floor_id == SPLIT_FLOOR_ID || prices.floors.contains_key(&floor_id) {
        return Ok(());
    }
    Err(format!(
        "floor pattern {floor_id} is not in co-op BuildPrices catalog; attach with \
         Lot::attach_coop_with_install or build_prices_from_install"
    ))
}

fn require_priced_wall_pattern(prices: &BuildPrices, pattern_id: u16) -> Result<(), String> {
    if pattern_id == 0
        || (248..=255).contains(&pattern_id)
        || prices.walls.contains_key(&pattern_id)
    {
        return Ok(());
    }
    Err(format!(
        "wallpaper pattern {pattern_id} is not in co-op BuildPrices catalog; attach with \
         Lot::attach_coop_with_install or build_prices_from_install"
    ))
}

fn verify_committed_buy_placement(
    world: &mut World,
    held_id: u16,
    purchase: &BuyPurchase,
    expected_position: [i32; 3],
    expected_facing: i16,
    expected_container: Option<(u16, i16)>,
    label: &str,
) -> Result<(), String> {
    if !world.objects.contains_key(&purchase.object) {
        return Err(format!(
            "{label} placement object {} vanished during USER_PLACEMENT callback",
            purchase.object
        ));
    }
    let held_obj = world.objects.get(&held_id).ok_or_else(|| {
        format!("{label} placement object {held_id} vanished during USER_PLACEMENT callback")
    })?;
    let post_facing = held_obj
        .data
        .get(DATA_FACING)
        .copied()
        .unwrap_or(0)
        .rem_euclid(8);
    if post_facing != expected_facing || purchase.facing.rem_euclid(8) != expected_facing {
        return Err(format!(
            "{label} placement facing drifted after commit from requested {expected_facing} to \
             {post_facing} (record {})",
            purchase.facing
        ));
    }
    let place = crate::placement::capture(world, held_id)
        .map_err(|e| format!("{label} placement capture failed after commit: {e}"))?;
    let post_pos = [place.position[0], place.position[1], place.level];
    if !place.on_lot || post_pos != expected_position {
        return Err(format!(
            "{label} placement position {post_pos:?} (on_lot={}) did not match requested \
             {expected_position:?} after commit",
            place.on_lot
        ));
    }
    let post_container = place
        .container
        .and_then(|cid| (place.slot >= 0).then_some((cid, i16::try_from(place.slot).unwrap_or(0))));
    if post_container != expected_container {
        return Err(format!(
            "{label} placement container {post_container:?} did not match requested \
             {expected_container:?} after commit"
        ));
    }
    if held_id == purchase.object {
        if purchase.position != expected_position {
            return Err(format!(
                "{label} committed record position {:?} did not match requested \
                 {expected_position:?}",
                purchase.position
            ));
        }
        if purchase.container != expected_container {
            return Err(format!(
                "{label} committed record container {:?} did not match requested \
                 {expected_container:?}",
                purchase.container
            ));
        }
    }
    Ok(())
}

fn snapshot_selections(session: &SessionState) -> BTreeMap<PlayerId, Option<u16>> {
    session
        .players
        .iter()
        .map(|(&pid, p)| (pid, p.selected_sim))
        .collect()
}

fn record_selection_deltas(
    before: &BTreeMap<PlayerId, Option<u16>>,
    after: &SessionState,
    out: &mut BTreeMap<PlayerId, Option<u16>>,
) {
    for (&pid, p) in &after.players {
        let prev = before.get(&pid).copied().flatten();
        if prev != p.selected_sim {
            out.insert(pid, p.selected_sim);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Program;
    use sims_content::Catalog;
    use sims_formats::behavior::{Behavior, Instruction};
    use sims_formats::saved_objects::{Frame, Interaction, Person};
    use sims_net::SessionConfig;
    use sims_sim::Object;

    mod wire_golden;

    fn test_person(id: u16, guid: u32, pos: [i32; 3]) -> Object {
        let idle = Interaction {
            join: 0,
            uid: 0,
            caller: 0,
            target: 0,
            icon: 0,
            table_index: -1,
            args: [0; 4],
            priority: 0,
            action: 0,
            attenuation: 0.0,
            flags: 0,
        };
        let person = Person {
            animation_events: 0,
            engaged: 0,
            appearance: Default::default(),
            accessories: Vec::new(),
            animations: Default::default(),
            routing_state: 0,
            floats: [0.0; 9],
            previous_motives: [0.0; 16],
            motives: [0.0; 16],
            data: vec![0; sims_sim::neighbors::PERSON_WORDS],
            routing_frames: 0,
            active: idle.clone(),
            last: idle,
            queue: Vec::new(),
            object_uses: Vec::new(),
            motive_deltas: Vec::new(),
        };
        let mut data = vec![0; 128];
        data[11] = id as i16;
        Object {
            id,
            guid,
            footprint: [0; 4],
            position: pos,
            unknown_short: 0,
            attributes: vec![0; 8],
            temps: [0; 8].into(),
            data,
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: Some(Box::new(person)),
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        }
    }

    fn test_object(id: u16, guid: u32, pos: [i32; 3]) -> Object {
        let mut data = vec![0; 128];
        data[11] = id as i16;
        Object {
            id,
            guid,
            footprint: [0; 4],
            position: pos,
            unknown_short: 0,
            attributes: vec![0; 8],
            temps: [0; 8].into(),
            data,
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        }
    }

    fn two_player_session(host_sim: Option<u16>, peer_sim: Option<u16>) -> SessionState {
        let mut session = SessionState::new("Host", None, SessionConfig::default());
        session.players.get_mut(&PlayerId(1)).unwrap().selected_sim = host_sim;
        session
            .players
            .get_mut(&PlayerId(1))
            .unwrap()
            .camera_rotation = CameraRotation::NORTH;
        session.players.insert(
            PlayerId(2),
            sims_net::PerPlayerState {
                player_id: PlayerId(2),
                name: "Peer".to_string(),
                role: PlayerRole::Peer,
                mode: PlayerMode::Live,
                selected_sim: peer_sim,
                camera_rotation: CameraRotation::SOUTH,
                endpoint_hint: None,
                transport_addr: None,
            },
        );
        session
    }

    fn run_expr_world() -> (Program, Catalog, World) {
        let make_tree = |args: u8, instructions: Vec<Instruction>| Behavior {
            format: 0x8002,
            kind: 0,
            args,
            locals: 0,
            revision: 0,
            instructions,
        };
        let mut behaviors = BTreeMap::new();
        // Tree 4096: Expression `Temp[0] := Global[3]`
        behaviors.insert(
            4096,
            make_tree(
                0,
                vec![Instruction {
                    opcode: 2,
                    on_true: 0xfe,
                    on_false: 0xff,
                    operands: [0, 0, 3, 0, 0, 5, 8, 6],
                }],
            ),
        );
        // Tree 4097: Expression `MyData[11] == Global[3]`
        behaviors.insert(
            4097,
            make_tree(
                0,
                vec![Instruction {
                    opcode: 2,
                    on_true: 0xfe,
                    on_false: 0xff,
                    operands: [11, 0, 3, 0, 0, 2, 3, 6],
                }],
            ),
        );
        // Tree 4098: Expression `Global[3] := Parameter[0]`
        behaviors.insert(
            4098,
            make_tree(
                1,
                vec![Instruction {
                    opcode: 2,
                    on_true: 0xfe,
                    on_false: 0xff,
                    operands: [3, 0, 0, 0, 0, 5, 6, 9],
                }],
            ),
        );
        // Tree 4099: Generic Sims Call 12 (tile_depth -> Temp[0])
        behaviors.insert(
            4099,
            make_tree(
                0,
                vec![Instruction {
                    opcode: 1,
                    on_true: 0xfe,
                    on_false: 0xff,
                    operands: [12, 0, 0, 0, 0, 0, 0, 0],
                }],
            ),
        );

        let mut libraries = BTreeMap::new();
        libraries.insert(
            0,
            crate::Library::from(crate::LibraryData {
                behaviors,
                ..crate::LibraryData::default()
            }),
        );
        let program = Program {
            global: 0,
            libraries,
            semi_globals: BTreeMap::new(),
            careers: None,
            career_texts_end: false,
            labels_hold_no_token: false,
            zoning: BTreeMap::new(),
            animations: Default::default(),
            people: Default::default(),
            icon_frames: None,
            wardrobe: None,
            ordered_wardrobe: None,
            character_files: Default::default(),
            expansions: 0,
            characters: Default::default(),
        };
        let objects_catalog = vec![
            sims_content::Object {
                guid: 0x1001,
                resource: 0,
                chunk: 1,
                kind: 2,
                master: 0,
            },
            sims_content::Object {
                guid: 0x1002,
                resource: 0,
                chunk: 2,
                kind: 2,
                master: 0,
            },
            sims_content::Object {
                guid: 0x1003,
                resource: 0,
                chunk: 3,
                kind: 2,
                master: 0,
            },
            sims_content::Object {
                guid: 0x2001,
                resource: 0,
                chunk: 4,
                kind: 4,
                master: 0,
            },
        ];
        let by_guid = objects_catalog
            .iter()
            .enumerate()
            .map(|(i, o)| (o.guid, i))
            .collect();
        let catalog = Catalog {
            global: 0,
            objects: objects_catalog,
            by_guid,
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        let mut world = World::empty();
        world.size = 64;
        world.globals = vec![0; 64];
        world.globals[GLOBAL_SELECTED] = 10;
        world.types.insert(1, 0x1001);
        world.types.insert(2, 0x1002);
        world.types.insert(3, 0x1003);
        world.types.insert(4, 0x2001);
        world
            .objects
            .insert(10, test_person(10, 0x1001, [160, 320, 1]));
        world
            .objects
            .insert(20, test_person(20, 0x1002, [160, 320, 1]));
        world
            .objects
            .insert(30, test_person(30, 0x1003, [160, 320, 1]));
        world
            .objects
            .insert(40, test_object(40, 0x2001, [160, 320, 1]));
        world.order = vec![10, 20, 30, 40];
        world.people = vec![10, 20, 30];
        world.objects.get_mut(&10).unwrap().selected = true;
        let _ = std::mem::size_of::<Frame>();
        (program, catalog, world)
    }

    #[test]
    fn global_3_policy_answers_per_player_selected_sim_and_activity_owner() {
        let (program, catalog, mut world) = run_expr_world();
        let mut ctx = CoopVmContext::new(two_player_session(Some(10), Some(20)));
        ctx.record_activity_owner(40, PlayerId(2));
        let coop_cell = RefCell::new(ctx);
        let interp = Interpreter {
            coop: Some(&coop_cell),
            ..Interpreter::new(&program, &catalog, Stream::Lot)
        };

        assert!(interp.run_tree(&mut world, 10, 4097, 0, &[], 100).unwrap());
        assert!(interp.run_tree(&mut world, 20, 4097, 0, &[], 100).unwrap());
        assert!(!interp.run_tree(&mut world, 30, 4097, 0, &[], 100).unwrap());

        interp.run_tree(&mut world, 40, 4096, 0, &[], 100).unwrap();
        assert_eq!(world.objects[&40].temps[0], 20);

        coop_cell.borrow_mut().activity_owners.clear();
        interp.run_tree(&mut world, 40, 4096, 0, &[], 100).unwrap();
        assert_eq!(world.objects[&40].temps[0], 10);
    }

    #[test]
    fn global_3_script_write_updates_only_affected_players_and_reconciles_host_projection() {
        let (program, catalog, mut world) = run_expr_world();
        let coop_cell = RefCell::new(CoopVmContext::new(two_player_session(Some(10), Some(20))));
        let interp = Interpreter {
            coop: Some(&coop_cell),
            ..Interpreter::new(&program, &catalog, Stream::Lot)
        };

        // Sim 20 (selected by Peer 2) writes Global[3] := 30.
        assert!(
            interp
                .run_tree(&mut world, 20, 4098, 0, &[30], 100)
                .unwrap()
        );
        {
            let ctx = coop_cell.borrow();
            assert_eq!(ctx.session.players[&PlayerId(1)].selected_sim, Some(10));
            assert_eq!(ctx.session.players[&PlayerId(2)].selected_sim, Some(30));
        }
        assert_eq!(world.selected(), Some(10));
        assert_eq!(world.globals[GLOBAL_SELECTED], 10);

        // Sim 10 (selected by Host 1) writes Global[3] := 20 -> host projection
        // (`world.selected()` + `world.globals[3]`) must reconcile immediately!
        assert!(
            interp
                .run_tree(&mut world, 10, 4098, 0, &[20], 100)
                .unwrap()
        );
        assert_eq!(
            coop_cell.borrow().session.players[&PlayerId(1)].selected_sim,
            Some(20)
        );
        assert_eq!(world.selected(), Some(20));
        assert_eq!(world.globals[GLOBAL_SELECTED], 20);
    }

    #[test]
    fn per_player_camera_rotation_drives_tile_depth_and_unselected_sim_uses_host() {
        let (program, catalog, mut world) = run_expr_world();
        let mut ctx = CoopVmContext::new(two_player_session(Some(10), Some(20)));
        // Even if Peer 2 owns an activity on unselected Sim 30, Sim 30 is a
        // person and must strictly fall back to the host's rotation (NORTH = 0),
        // even when `stack_object` is Peer 2's selected Sim (20)!
        ctx.record_activity_owner(30, PlayerId(2));
        let coop_cell = RefCell::new(ctx);
        let interp = Interpreter {
            view_rotation: 0,
            coop: Some(&coop_cell),
            ..Interpreter::new(&program, &catalog, Stream::Lot)
        };

        interp.run_tree(&mut world, 10, 4099, 40, &[], 100).unwrap();
        interp.run_tree(&mut world, 20, 4099, 40, &[], 100).unwrap();
        interp.run_tree(&mut world, 30, 4099, 20, &[], 100).unwrap();
        assert_eq!(world.objects[&10].temps[0], -30);
        assert_eq!(world.objects[&20].temps[0], -96);
        assert_eq!(
            world.objects[&30].temps[0], -30,
            "unselected Sim must never borrow another player's camera"
        );
    }

    #[test]
    fn single_player_leaves_global_3_read_only() {
        let (program, catalog, mut world) = run_expr_world();
        let interp = Interpreter::new(&program, &catalog, Stream::Lot);
        let err = interp.run_tree(&mut world, 10, 4098, 0, &[30], 100);
        assert!(err.is_err(), "single-player must keep Global 3 read-only");
        assert_eq!(world.globals[GLOBAL_SELECTED], 10);
    }

    #[test]
    fn player_mode_maps_to_simulator_global_19_encoding() {
        assert_eq!(player_mode_to_panel_mode(PlayerMode::Live), PanelMode::Live);
        assert_eq!(
            player_mode_to_panel_mode(PlayerMode::Build),
            PanelMode::Build
        );
        assert_eq!(player_mode_to_panel_mode(PlayerMode::Buy), PanelMode::Buy);
    }

    #[test]
    fn resolve_cancel_uid_handles_large_serials_and_rejects_wrap_collision() {
        let (_, _, mut world) = run_expr_world();
        let person = world.objects.get_mut(&10).unwrap().person.as_mut().unwrap();
        person.active.uid = 40_000;
        let mut q1 = person.active.clone();
        q1.uid = 100_000;
        person.queue.push(q1);

        assert_eq!(
            resolve_cancel_uid(&world, 10, cancel_uid_to_wire(40_000)).unwrap(),
            Some(40_000)
        );
        assert_eq!(
            resolve_cancel_uid(&world, 10, cancel_uid_to_wire(100_000)).unwrap(),
            Some(100_000)
        );
        assert_eq!(resolve_cancel_uid(&world, 10, 123).unwrap(), None);

        // Two interactions sharing low 16 bits (40_000 and 40_000 + 65_536) must
        // refuse deterministically rather than cancelling the wrong one.
        let person = world.objects.get_mut(&10).unwrap().person.as_mut().unwrap();
        let mut q2 = person.active.clone();
        q2.uid = 40_000 + 65_536;
        person.queue.push(q2);
        assert!(resolve_cancel_uid(&world, 10, cancel_uid_to_wire(40_000)).is_err());
    }

    fn synthetic_coop_lot(
        program: Program,
        catalog: impl Into<std::sync::Arc<Catalog>>,
        world: World,
        frames: Frames,
    ) -> Lot {
        use crate::boot::{Finished, LoadReport};
        use crate::play::Play;
        use sims_sim::motives::{Curve, Rates, Tuning};
        let rates = || Rates::from_lookup(0, |_| None);
        let curve = |motive| Curve::parse(motive, "(-100;1)(100;1)", 8);
        let tuning = Tuning {
            rates: [rates(), rates(), rates()],
            adult_mood: vec![curve(7)],
            child_mood: vec![curve(7)],
        };
        let catalog: std::sync::Arc<Catalog> = catalog.into();
        let fast = crate::program::ProgramFast::build(&program, &catalog);
        Lot {
            program,
            removed: Vec::new(),
            auto_save_requested: false,
            fast,
            catalog,
            surfaces: sims_content::Surfaces::default(),
            architecture_prices: crate::lifecycle::LotPrices::default(),
            world,
            tuning: Some(tuning),
            player: Answers::default(),
            frames,
            ticks: 0,
            start: 0,
            load: LoadReport {
                finished: Some(Finished {
                    indicators_made: false,
                    sim: Some(10),
                    counted: 0,
                }),
                ..LoadReport::default()
            },
            halted: false,
            play: Play::default(),
            asks: false,
            answered: false,
            answered_emergency: false,
            asking: None,
            asking_special_panel: None,
            special_panels: crate::SpecialPanels::default(),
            special_panel_responses: std::collections::VecDeque::new(),
            view_rotation: 0,
            floor_rotation: 0,
            view_centre: None,
            replay_view: None,
            last_dialog_text: String::new(),
            character_names: BTreeMap::new(),
            default_character_name: String::new(),
            lot_name: String::new(),
            lot_description: String::new(),
            loaded: [0; 32],
            buy_undo: Vec::new(),
            buy_redo: Vec::new(),
            buy_orphans: Vec::new(),
            active_buy_cursor: None,
            declined_trip: None,
            build_undo: Vec::new(),
            build_redo: Vec::new(),
            undo_order: Vec::new(),
            redo_order: Vec::new(),
            active_wall_cursor: None,
            host_clock: None,
            neighborhood_origin: None,
            committed_outfits: std::collections::BTreeMap::new(),
            coop: None,
            deferred_offline_sync: None,
            move_objects: false,
            live_pip: true,
            nonzero_low_pointer_checks: BTreeSet::new(),
            deferred_joiners: None,
        }
    }

    #[test]
    fn tutorial_lot_refused_and_duplicate_batch_rejected() {
        let (program, catalog, mut world) = run_expr_world();
        world.globals[GLOBAL_TUTORIAL] = 1;
        let mut lot =
            synthetic_coop_lot(program.clone(), catalog.clone(), world, Frames::default());
        let session = two_player_session(Some(10), Some(20));
        assert!(
            lot.attach_coop(session.clone()).is_err(),
            "tutorial lots (Global 26 != 0) must be rejected in co-op mode"
        );

        let (_, _, mut world2) = run_expr_world();
        for obj in world2.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        let mut lot2 = synthetic_coop_lot(program, catalog, world2, Frames::parse("none").unwrap());
        let mut s = session;
        lot2.attach_coop_context(
            CoopVmContext::new(s.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");
        let batch1 = TickBatch {
            epoch: s.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let applied1 = s.apply_batch(&batch1).expect("apply batch 1");
        let _ = lot2.apply_coop_batch(&applied1, &mut s).expect("tick 1");
        // Re-applying tick 1 must fail deterministically!
        let err = lot2.apply_coop_batch(&applied1, &mut s).unwrap_err();
        assert!(matches!(
            err,
            CoopError::Session(SessionError::UnexpectedTick {
                expected: Tick(2),
                actual: Tick(1)
            })
        ));
    }

    #[test]
    fn blocking_dialog_same_batch_valid_answer_frozen_replay_and_snapshot() {
        use sims_sim::Dialog;
        // Build a synthetic non-tutorial lot with a pending 2-button modal
        // dialog record on object 40 (offers statuses [2, 3], kind 1).
        let (mut program, catalog, mut world) = run_expr_world();
        // Give object 40 a definition so scheduler/end-of-update handles it cleanly.
        for chunk in 1..=4 {
            program
                .libraries
                .get_mut(&0)
                .unwrap()
                .definitions
                .insert(chunk, [0; crate::DEFINITION_WORDS]);
        }
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        // Push a NEW modal Yes/No dialog (kind 1, modal bit 7 clear, non-inform bit 0 clear).
        world.dialogs.records.push(Dialog {
            caller: 40,
            operands: [0, 0, 0, 0, 0, 1, 0, 0],
            status: 0,
        });

        let mut host_lot = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            Frames::parse("none").unwrap(),
        );
        let mut peer_lot = synthetic_coop_lot(
            program,
            catalog,
            world,
            Frames::default(), // intentionally different local schedule!
        );

        let mut session = two_player_session(Some(10), Some(20));
        let host_ctx =
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap());
        host_lot.attach_coop_context(host_ctx).expect("attach host");

        // Tick 1: stepping hits the non-tutorial blocking dialog and freezes `FrozenDialogTick`.
        let b1 = TickBatch {
            epoch: session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let a1 = session.apply_batch(&b1).unwrap();
        let r1 = host_lot.apply_coop_batch(&a1, &mut session).unwrap();
        assert!(!r1.stepped);
        let (dlg_id, shown) = r1.opened_dialog.expect("blocking dialog opens");
        assert_eq!(shown.answers, &[2, 3]);
        assert!(session.is_paused());

        // Intervening changes while the dialog waits: Free Will + selection + camera rotation.
        let b2 = TickBatch {
            epoch: session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: vec![
                StampedCommand {
                    tick: Tick(2),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: Command::SetFreeWill { enabled: false },
                },
                StampedCommand {
                    tick: Tick(2),
                    sequence: 1,
                    issuer: PlayerId(2),
                    command: Command::SelectPerson { sim_id: Some(30) },
                },
                StampedCommand {
                    tick: Tick(2),
                    sequence: 2,
                    issuer: PlayerId(2),
                    command: Command::SetCameraRotation {
                        rotation: CameraRotation::WEST,
                    },
                },
            ],
        };
        let a2 = session.apply_batch(&b2).unwrap();
        let r2 = host_lot.apply_coop_batch(&a2, &mut session).unwrap();
        assert!(!r2.stepped);
        // Pre-tick world must stay untouched while frozen (Free Will still 0/original!).
        assert_eq!(host_lot.world().globals[GLOBAL_FREE_WILL], 1);

        // Mid-dialog snapshot restore onto peer with DIFFERENT local `Frames`:
        let snap = host_lot.coop_snapshot_bytes().expect("mid-dialog snap");
        let fp2 = host_lot.coop_state_fingerprint(&session);
        peer_lot
            .restore_coop_snapshot_verified(&snap, session.clone(), fp2)
            .expect("verified mid-dialog restore");
        assert!(peer_lot.asking().is_some());
        assert_eq!(
            peer_lot.coop().unwrap().frames,
            Frames::parse("none").unwrap()
        );

        // Tick 3: invalid answer (status 99) from Host followed by VALID answer (status 3)
        // from Peer in the SAME batch, PLUS explicit pause so replay waits!
        let mut peer_session = session.clone();
        let b3 = TickBatch {
            epoch: session.epoch,
            tick: Tick(3),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: vec![
                StampedCommand {
                    tick: Tick(3),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: Command::SetPaused { paused: true },
                },
                StampedCommand {
                    tick: Tick(3),
                    sequence: 1,
                    issuer: PlayerId(1),
                    command: Command::AnswerBlockingDialog {
                        dialog_id: dlg_id,
                        answer: sims_net::DialogAnswer {
                            status: 99,
                            bitmap_id: None,
                            text: None,
                        },
                    },
                },
                StampedCommand {
                    tick: Tick(3),
                    sequence: 2,
                    issuer: PlayerId(2),
                    command: Command::AnswerBlockingDialog {
                        dialog_id: dlg_id,
                        answer: sims_net::DialogAnswer {
                            status: 3,
                            bitmap_id: None,
                            text: None,
                        },
                    },
                },
            ],
        };
        let a3_h = session.apply_batch(&b3).unwrap();
        let a3_p = peer_session.apply_batch(&b3).unwrap();
        let r3_h = host_lot.apply_coop_batch(&a3_h, &mut session).unwrap();
        let r3_p = peer_lot.apply_coop_batch(&a3_p, &mut peer_session).unwrap();
        assert!(!r3_h.stepped, "explicit pause holds replay until unpaused");
        assert!(matches!(
            r3_h.command_results[1].1,
            CoopCommandStatus::Refused(_)
        ));
        assert!(matches!(
            r3_h.command_results[2].1,
            CoopCommandStatus::DialogAnswered {
                winner: PlayerId(2),
                ..
            }
        ));
        assert_eq!(r3_h.state_fingerprint, r3_p.state_fingerprint);
        assert!(session.open_dialogs.is_empty());

        // Answered-but-paused snapshot restore must also match bit-for-bit!
        let snap_ans = host_lot.coop_snapshot_bytes().expect("answered snap");
        let mut joiner = synthetic_coop_lot(
            host_lot.program.clone(),
            host_lot.catalog.clone(),
            World::empty(),
            Frames::default(),
        );
        joiner
            .restore_coop_snapshot_verified(&snap_ans, session.clone(), r3_h.state_fingerprint)
            .expect("answered-but-paused snapshot restore");

        // Tick 4: unpause -> replay runs with frozen pre-tick context, then applies
        // deferred Free Will (false) and preserves Peer 2's intervening selection (30)!
        let mut joiner_session = session.clone();
        let b4 = TickBatch {
            epoch: session.epoch,
            tick: Tick(4),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: vec![StampedCommand {
                tick: Tick(4),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetPaused { paused: false },
            }],
        };
        let a4_h = session.apply_batch(&b4).unwrap();
        let a4_p = peer_session.apply_batch(&b4).unwrap();
        let a4_j = joiner_session.apply_batch(&b4).unwrap();
        let r4_h = host_lot.apply_coop_batch(&a4_h, &mut session).unwrap();
        let r4_p = peer_lot.apply_coop_batch(&a4_p, &mut peer_session).unwrap();
        let r4_j = joiner.apply_coop_batch(&a4_j, &mut joiner_session).unwrap();
        assert!(r4_h.stepped && r4_p.stepped && r4_j.stepped);
        assert_eq!(r4_h.state_fingerprint, r4_p.state_fingerprint);
        assert_eq!(r4_h.state_fingerprint, r4_j.state_fingerprint);
        assert_eq!(
            host_lot.world().globals[GLOBAL_FREE_WILL],
            0,
            "deferred Free Will change must apply once dialog replay completes"
        );
        assert_eq!(
            session.players[&PlayerId(2)].selected_sim,
            Some(30),
            "intervening selection must be preserved after replay"
        );
    }

    /// `Command::AnswerNonModalDialog`: co-op play mode shows a dialog that
    /// does not stop the game, and every peer answers the same record, once,
    /// between the same two ticks.
    #[test]
    fn a_non_modal_dialog_is_shown_in_co_op_and_answered_once_by_command() {
        use sims_sim::Dialog;
        let (mut program, catalog, mut world) = run_expr_world();
        for chunk in 1..=4 {
            program
                .libraries
                .get_mut(&0)
                .unwrap()
                .definitions
                .insert(chunk, [0; crate::DEFINITION_WORDS]);
        }
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        // A NEW non-modal Yes/No dialog (kind 1, operand 7 bit 7 set).
        let operands = [0, 0, 0, 0, 0, 1, 0, 0x80];
        world.dialogs.records.push(Dialog {
            caller: 40,
            operands,
            status: 0,
        });
        let frames = || Frames::parse("none").unwrap();
        let mut host_lot =
            synthetic_coop_lot(program.clone(), catalog.clone(), world.clone(), frames());
        let mut peer_lot = synthetic_coop_lot(program, catalog, world, frames());
        let mut session = two_player_session(Some(10), Some(20));
        let mut peer_session = session.clone();
        for lot in [&mut host_lot, &mut peer_lot] {
            lot.attach_coop_context(
                CoopVmContext::new(session.clone())
                    .with_frames(frames())
                    .with_play_mode(true),
            )
            .expect("attach");
        }
        let epoch = session.epoch;
        let batch = |tick: u64, commands: Vec<(u32, Command)>| TickBatch {
            epoch,
            tick: Tick(tick),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: commands
                .into_iter()
                .enumerate()
                .map(|(sequence, (player, command))| StampedCommand {
                    tick: Tick(tick),
                    sequence: sequence as u32,
                    issuer: PlayerId(player),
                    command,
                })
                .collect(),
        };
        let answer = |operands: [u8; 8], status: u8| Command::AnswerNonModalDialog {
            caller: 40,
            operands,
            answer: sims_net::DialogAnswer {
                status,
                bitmap_id: None,
                text: None,
            },
        };

        // Tick 1 shows it and goes on: no blocking dialog opens.
        let b1 = batch(1, Vec::new());
        let r1_h = host_lot
            .apply_coop_batch(&session.apply_batch(&b1).unwrap(), &mut session)
            .unwrap();
        let r1_p = peer_lot
            .apply_coop_batch(&peer_session.apply_batch(&b1).unwrap(), &mut peer_session)
            .unwrap();
        assert!(r1_h.stepped && r1_h.opened_dialog.is_none());
        assert_eq!(r1_h.update.as_ref().unwrap().non_modal_shown, vec![40]);
        assert_eq!(r1_h.state_fingerprint, r1_p.state_fingerprint);
        assert_eq!(host_lot.non_modal_dialogs().len(), 1);
        // Outside the command, a peer cannot answer it alone.
        assert_eq!(
            host_lot.answer_non_modal(40, 2, None),
            Err(NonModalAnswerError::Coop)
        );

        // Tick 2: an answer for other operands (a record since replaced) is
        // ignored, one the dialog does not offer is refused, the peer's
        // answer wins, and the host's later one finds it answered.
        let stale = [0, 0, 0, 0, 7, 1, 0, 0x80];
        let b2 = batch(
            2,
            vec![
                (1, answer(stale, 2)),
                (1, answer(operands, 4)),
                (2, answer(operands, 3)),
                (1, answer(operands, 2)),
            ],
        );
        let r2_h = host_lot
            .apply_coop_batch(&session.apply_batch(&b2).unwrap(), &mut session)
            .unwrap();
        let r2_p = peer_lot
            .apply_coop_batch(&peer_session.apply_batch(&b2).unwrap(), &mut peer_session)
            .unwrap();
        let statuses: Vec<_> = r2_h
            .command_results
            .iter()
            .map(|(_, s)| s.clone())
            .collect();
        assert_eq!(
            statuses[0],
            CoopCommandStatus::IgnoredBySession(CommandIgnoreReason::DialogAlreadyAnswered)
        );
        assert!(matches!(statuses[1], CoopCommandStatus::Refused(_)));
        assert_eq!(statuses[2], CoopCommandStatus::Applied);
        assert_eq!(
            statuses[3],
            CoopCommandStatus::IgnoredBySession(CommandIgnoreReason::DialogAlreadyAnswered)
        );
        assert_eq!(
            statuses,
            r2_p.command_results
                .iter()
                .map(|(_, s)| s.clone())
                .collect::<Vec<_>>()
        );
        assert_eq!(r2_h.state_fingerprint, r2_p.state_fingerprint);
        assert!(host_lot.non_modal_dialogs().is_empty());
        assert!(
            host_lot
                .world()
                .dialogs
                .records
                .iter()
                .all(|r| r.status != 1),
            "the peer's answer took the record"
        );
    }

    /// Two text-entry dialogs that do not stop the game, answered by
    /// command with different text: every peer keeps each caller's own
    /// text, the fingerprint holds them, and a joiner's snapshot carries
    /// them (`Saved` format 14).
    #[test]
    fn each_text_entry_answer_in_co_op_keeps_its_own_text_on_every_peer() {
        use sims_sim::Dialog;
        let (mut program, catalog, mut world) = run_expr_world();
        for chunk in 1..=4 {
            program
                .libraries
                .get_mut(&0)
                .unwrap()
                .definitions
                .insert(chunk, [0; crate::DEFINITION_WORDS]);
        }
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        // Two NEW non-modal text fields (kind 3, operand 7 bit 7 set).
        let operands = [0, 0, 0, 0, 0, 3, 0, 0x80];
        for caller in [30, 40] {
            world.dialogs.records.push(Dialog {
                caller,
                operands,
                status: 0,
            });
        }
        let frames = || Frames::parse("none").unwrap();
        let mut host_lot =
            synthetic_coop_lot(program.clone(), catalog.clone(), world.clone(), frames());
        let mut peer_lot = synthetic_coop_lot(program.clone(), catalog.clone(), world, frames());
        let mut session = two_player_session(Some(10), Some(20));
        let mut peer_session = session.clone();
        for lot in [&mut host_lot, &mut peer_lot] {
            lot.attach_coop_context(
                CoopVmContext::new(session.clone())
                    .with_frames(frames())
                    .with_play_mode(true),
            )
            .expect("attach");
        }
        let epoch = session.epoch;
        let batch = |tick: u64, commands: Vec<(u32, Command)>| TickBatch {
            epoch,
            tick: Tick(tick),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: commands
                .into_iter()
                .enumerate()
                .map(|(sequence, (player, command))| StampedCommand {
                    tick: Tick(tick),
                    sequence: sequence as u32,
                    issuer: PlayerId(player),
                    command,
                })
                .collect(),
        };
        let answer = |caller: u16, text: &str| Command::AnswerNonModalDialog {
            caller,
            operands,
            answer: sims_net::DialogAnswer {
                status: 2,
                bitmap_id: None,
                text: Some(text.to_owned()),
            },
        };
        let mut step = |tick: u64, commands: Vec<(u32, Command)>| {
            let b = batch(tick, commands);
            let h = host_lot
                .apply_coop_batch(&session.apply_batch(&b).unwrap(), &mut session)
                .unwrap();
            let p = peer_lot
                .apply_coop_batch(&peer_session.apply_batch(&b).unwrap(), &mut peer_session)
                .unwrap();
            assert_eq!(h.state_fingerprint, p.state_fingerprint);
            h.command_results
                .into_iter()
                .map(|(_, s)| s)
                .collect::<Vec<_>>()
        };
        assert!(step(1, Vec::new()).is_empty());
        assert_eq!(
            step(2, vec![(2, answer(40, "Bob")), (1, answer(30, "Ann"))]),
            [CoopCommandStatus::Applied, CoopCommandStatus::Applied]
        );
        let texts = BTreeMap::from([(30, vec!["Ann".to_owned()]), (40, vec!["Bob".to_owned()])]);
        assert_eq!(host_lot.world().dialogs.texts, texts);
        assert_eq!(peer_lot.world().dialogs.texts, texts);
        // The global is untouched until a caller reads its answer.
        assert_eq!(host_lot.last_dialog_text(), "");

        // A joiner restores both texts from the snapshot, and the
        // fingerprint holds them: one text changed, it differs.
        let fingerprint = host_lot.coop_state_fingerprint(&session);
        let snap = host_lot.coop_snapshot_bytes().expect("snapshot");
        let mut joiner =
            synthetic_coop_lot(program.clone(), catalog.clone(), World::empty(), frames());
        joiner
            .restore_coop_snapshot_verified(&snap, session.clone(), fingerprint)
            .expect("restore with the texts");
        assert_eq!(joiner.world().dialogs.texts, texts);
        let hash = joiner.coop_world_hash();
        joiner
            .world
            .dialogs
            .texts
            .insert(40, vec!["Bea".to_owned()]);
        assert_ne!(joiner.coop_world_hash(), hash, "the fingerprint holds them");
    }

    /// `Command::AnswerNonModalPrompt`: a prompt keeps its identity while
    /// it is shown, the same record asked again after an answer is a new
    /// prompt, a late answer to the old one is ignored on every peer, and
    /// the table travels in the co-op snapshot and the fingerprint.
    #[test]
    fn a_late_answer_does_not_reach_the_same_prompt_asked_again() {
        use sims_sim::Dialog;
        let (mut program, catalog, mut world) = run_expr_world();
        for chunk in 1..=4 {
            program
                .libraries
                .get_mut(&0)
                .unwrap()
                .definitions
                .insert(chunk, [0; crate::DEFINITION_WORDS]);
        }
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        // The same non-modal Yes/No prompt twice: once answered, the
        // second is what its caller asking again leaves shown.
        let operands = [0, 0, 0, 0, 0, 1, 0, 0x80];
        for _ in 0..2 {
            world.dialogs.records.push(Dialog {
                caller: 40,
                operands,
                status: 0,
            });
        }
        let frames = || Frames::parse("none").unwrap();
        let mut host_lot =
            synthetic_coop_lot(program.clone(), catalog.clone(), world.clone(), frames());
        let mut peer_lot = synthetic_coop_lot(program.clone(), catalog.clone(), world, frames());
        let mut session = two_player_session(Some(10), Some(20));
        let mut peer_session = session.clone();
        for lot in [&mut host_lot, &mut peer_lot] {
            lot.attach_coop_context(
                CoopVmContext::new(session.clone())
                    .with_frames(frames())
                    .with_play_mode(true),
            )
            .expect("attach");
            assert_eq!(
                lot.coop_non_modal_prompt(40, operands),
                None,
                "not shown yet"
            );
        }
        let epoch = session.epoch;
        let batch = |tick: u64, commands: Vec<(u32, Command)>| TickBatch {
            epoch,
            tick: Tick(tick),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: commands
                .into_iter()
                .enumerate()
                .map(|(sequence, (player, command))| StampedCommand {
                    tick: Tick(tick),
                    sequence: sequence as u32,
                    issuer: PlayerId(player),
                    command,
                })
                .collect(),
        };
        let answer = |prompt: u64, status: u8| Command::AnswerNonModalPrompt {
            prompt,
            caller: 40,
            operands,
            answer: sims_net::DialogAnswer {
                status,
                bitmap_id: None,
                text: None,
            },
        };
        type Peer<'a> = (&'a mut Lot, &'a mut SessionState);
        let run = |host: Peer<'_>, peer: Peer<'_>, tick: u64, commands: Vec<(u32, Command)>| {
            let (host_lot, session) = host;
            let (peer_lot, peer_session) = peer;
            let b = batch(tick, commands);
            let h = host_lot
                .apply_coop_batch(&session.apply_batch(&b).unwrap(), session)
                .unwrap();
            let p = peer_lot
                .apply_coop_batch(&peer_session.apply_batch(&b).unwrap(), peer_session)
                .unwrap();
            assert_eq!(h.state_fingerprint, p.state_fingerprint);
            let statuses: Vec<_> = h.command_results.iter().map(|(_, s)| s.clone()).collect();
            let peer: Vec<_> = p.command_results.iter().map(|(_, s)| s.clone()).collect();
            assert_eq!(statuses, peer);
            (
                statuses,
                host_lot.coop_non_modal_prompt(40, operands),
                host_lot.world().dialogs.records.clone(),
            )
        };
        let ignored =
            CoopCommandStatus::IgnoredBySession(CommandIgnoreReason::DialogAlreadyAnswered);

        // Tick 1 shows both; the caller's first is its prompt.
        let (_, first, _) = run(
            (&mut host_lot, &mut session),
            (&mut peer_lot, &mut peer_session),
            1,
            Vec::new(),
        );
        let first = first.expect("a prompt");
        // Tick 2: a prompt never given is ignored; the shown one keeps its
        // identity across a tick that answers nothing.
        let (statuses, kept, _) = run(
            (&mut host_lot, &mut session),
            (&mut peer_lot, &mut peer_session),
            2,
            vec![(2, answer(first + 7, 3))],
        );
        assert_eq!(statuses, vec![ignored.clone()]);
        assert_eq!(kept, Some(first));
        // Tick 3: the host's answer wins; the peer's in the same batch, for
        // the prompt it saw, finds it answered; the record asked again is
        // a new prompt once the tick runs.
        let (statuses, second, records) = run(
            (&mut host_lot, &mut session),
            (&mut peer_lot, &mut peer_session),
            3,
            vec![(1, answer(first, 2)), (2, answer(first, 3))],
        );
        assert_eq!(statuses, vec![CoopCommandStatus::Applied, ignored.clone()]);
        let second = second.expect("the prompt asked again");
        assert_ne!(second, first);
        assert_eq!(records.iter().map(|r| r.status).collect::<Vec<_>>(), [2, 1]);
        // Tick 4: the peer's late answer to the first prompt does not
        // answer the same record asked again.
        let (statuses, still, records) = run(
            (&mut host_lot, &mut session),
            (&mut peer_lot, &mut peer_session),
            4,
            vec![(2, answer(first, 3))],
        );
        assert_eq!(statuses, vec![ignored]);
        assert_eq!(still, Some(second));
        assert_eq!(records.iter().map(|r| r.status).collect::<Vec<_>>(), [2, 1]);

        // A joiner restores the table from the snapshot, and the
        // fingerprint (which holds it) matches.
        let fingerprint = host_lot.coop_state_fingerprint(&session);
        let snap = host_lot.coop_snapshot_bytes().expect("snapshot");
        let mut joiner =
            synthetic_coop_lot(program.clone(), catalog.clone(), World::empty(), frames());
        joiner
            .restore_coop_snapshot_verified(&snap, session.clone(), fingerprint)
            .expect("restore with the prompt table");
        assert_eq!(joiner.coop_non_modal_prompt(40, operands), Some(second));
        // Without the table (a snapshot written before it), it is rebuilt
        // from the shown records, with numbers of its own.
        let envelope_len = snap.len()
            - postcard::to_allocvec(&host_lot.coop.as_ref().unwrap().non_modal_prompts)
                .unwrap()
                .len();
        let mut old = synthetic_coop_lot(program, catalog, World::empty(), frames());
        old.restore_coop_snapshot(&snap[..envelope_len], session.clone())
            .expect("restore without the prompt table");
        assert_eq!(old.coop_non_modal_prompt(40, operands), Some(1));
        assert_ne!(
            old.coop_world_hash(),
            joiner.coop_world_hash(),
            "the fingerprint holds the table"
        );

        // The answer to the prompt shown is taken.
        let (statuses, gone, records) = run(
            (&mut host_lot, &mut session),
            (&mut peer_lot, &mut peer_session),
            5,
            vec![(2, answer(second, 3))],
        );
        assert_eq!(statuses, vec![CoopCommandStatus::Applied]);
        assert_eq!(gone, None);
        assert_eq!(records.iter().map(|r| r.status).collect::<Vec<_>>(), [2, 3]);
    }

    #[test]
    fn sequential_batch_selection_and_mode_gating() {
        let (program, catalog, mut world) = run_expr_world();
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        let mut session = two_player_session(Some(10), Some(20));
        lot.attach_coop_context(
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");

        // Same batch: Peer 2 selects invalid ID 9999 -> refused WITHOUT clobbering 20;
        // then selects valid 30 -> applied; then selects invalid 8888 -> refused WITHOUT clobbering 30!
        // Also BuyBuild in Live mode -> refused!
        let b1 = TickBatch {
            epoch: session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: vec![
                StampedCommand {
                    tick: Tick(1),
                    sequence: 0,
                    issuer: PlayerId(2),
                    command: Command::SelectPerson { sim_id: Some(9999) },
                },
                StampedCommand {
                    tick: Tick(1),
                    sequence: 1,
                    issuer: PlayerId(2),
                    command: Command::SelectPerson { sim_id: Some(30) },
                },
                StampedCommand {
                    tick: Tick(1),
                    sequence: 2,
                    issuer: PlayerId(2),
                    command: Command::SelectPerson { sim_id: Some(8888) },
                },
                StampedCommand {
                    tick: Tick(1),
                    sequence: 3,
                    issuer: PlayerId(1),
                    command: Command::BuyBuild(BuyBuildEdit::PlaceWall {
                        x: 5,
                        y: 5,
                        level: 1,
                        style: 1,
                        pattern: 0,
                    }),
                },
            ],
        };
        let a1 = session.apply_batch(&b1).unwrap();
        let r1 = lot.apply_coop_batch(&a1, &mut session).unwrap();
        assert!(matches!(
            r1.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert_eq!(r1.command_results[1].1, CoopCommandStatus::Applied);
        assert!(matches!(
            r1.command_results[2].1,
            CoopCommandStatus::Refused(_)
        ));
        assert!(matches!(
            r1.command_results[3].1,
            CoopCommandStatus::Refused(_)
        ));
        assert_eq!(
            session.players[&PlayerId(2)].selected_sim,
            Some(30),
            "invalid SelectPerson must never clobber valid selection in the same batch"
        );
    }

    #[test]
    fn restore_coop_snapshot_is_transactional_on_error() {
        let (program, catalog, mut world) = run_expr_world();
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        let mut session = two_player_session(Some(10), Some(20));
        lot.attach_coop_context(
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");
        let before_fp = lot.coop_state_fingerprint(&session);
        let snap = lot.coop_snapshot_bytes().unwrap();
        let pending_joiner = crate::travel::DeferredJoiners {
            tail_traveler: 0x1111_2222,
            tail_tree: 0x1004,
            members: vec![0x3333_4444],
            pending_reset: Vec::new(),
        };
        lot.deferred_joiners = Some(pending_joiner.clone());
        let with_joiner_fp = lot.coop_state_fingerprint(&session);
        assert_ne!(
            with_joiner_fp, before_fp,
            "deferred_joiners must be covered by coop_state_fingerprint"
        );

        // Corrupt expected fingerprint -> restore must fail AND leave `lot` completely intact
        // (including any pending `deferred_joiners` recovery state)!
        let bad_fp = StateFingerprint([0xaa; 32]);
        assert!(
            lot.restore_coop_snapshot_verified(&snap, session.clone(), bad_fp)
                .is_err()
        );
        assert_eq!(lot.coop_state_fingerprint(&session), with_joiner_fp);
        assert_eq!(lot.deferred_joiners, Some(pending_joiner.clone()));

        // Open dialog in session without dialog metadata in raw Saved -> refused & intact!
        session.open_blocking_dialog(DialogId(1), 40, Tick(1));
        let raw_saved = lot.save().unwrap().encode();
        assert!(lot.restore_coop_snapshot(&raw_saved, session).is_err());
        assert!(lot.coop().is_some());
        assert_eq!(lot.deferred_joiners, Some(pending_joiner));
    }

    #[test]
    fn frozen_dialog_replay_preserves_intervening_reselection_and_idle_speed() {
        use sims_sim::Dialog;
        let (mut program, catalog, mut world) = run_expr_world();
        // Residential zoning so `World::idle_speed(true)` transitions
        // `(globals[16], globals[18])` from `(760, -1)` to `(1000, 760)` when
        // all Sims are sleeping (`motives[11] < 0`).
        world.globals[10] = 5;
        world.globals[18] = -1;
        program.zoning.insert(5, 1);
        // Tree 4100 on Sim 20:
        //   0: `Global[3] := 30` (script rewrites everyone who had Sim 20 selected -> Sim 30)
        //   1: `Sleep(Parameter[0])` (yield cleanly so the outermost thread never returns)
        program.libraries.get_mut(&0).unwrap().behaviors.insert(
            4100,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 1,
                locals: 0,
                revision: 0,
                instructions: vec![
                    Instruction {
                        opcode: 2,
                        on_true: 1,
                        on_false: 0xff,
                        operands: [3, 0, 30, 0, 0, 5, 6, 7],
                    },
                    Instruction {
                        opcode: 0,
                        on_true: 1,
                        on_false: 1,
                        operands: [0; 8],
                    },
                ],
            },
        );
        for chunk in 1..=4 {
            program
                .libraries
                .get_mut(&0)
                .unwrap()
                .definitions
                .insert(chunk, [0; crate::DEFINITION_WORDS]);
        }
        for obj in world.objects.values_mut() {
            obj.registry_word = Some(0);
            obj.set_flags(SCHEDULER_READY, false);
            if let Some(person) = obj.person.as_mut() {
                person.motives[11] = -10.0;
            }
        }
        // Object 40 runs Tree 4100 (with `stack_object = 20`) during the tick
        // that also opens a dialog.
        {
            let obj40 = world.objects.get_mut(&40).unwrap();
            obj40.registry_word = Some(0);
            obj40.set_countdown(-1);
            obj40.set_flags(SCHEDULER_READY, true);
            assert_ne!(obj40.flags() & SCHEDULER_READY, 0);
            obj40.stack.push(Frame {
                tree: 4100,
                node: 0,
                stack_object: 20,
                parameters: [5].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 4,
            });
        }
        world.dialogs.records.push(Dialog {
            caller: 40,
            operands: [0, 0, 0, 0, 0, 1, 0, 0],
            status: 0,
        });

        let mut host_lot = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            Frames::parse("none").unwrap(),
        );
        let mut peer_lot =
            synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());

        // Both Peer 2 and Peer 3 start on Sim 20.
        let mut session = two_player_session(Some(10), Some(20));
        session.players.insert(
            PlayerId(3),
            sims_net::PerPlayerState {
                player_id: PlayerId(3),
                name: "Carol".to_string(),
                role: PlayerRole::Peer,
                mode: PlayerMode::Live,
                selected_sim: Some(20),
                camera_rotation: CameraRotation::EAST,
                endpoint_hint: None,
                transport_addr: None,
            },
        );
        host_lot
            .attach_coop_context(
                CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
            )
            .expect("attach");
        assert_eq!(host_lot.world().globals[16], 760);

        // Tick 1: dialog opens -> pre-tick context frozen.
        let b1 = TickBatch {
            epoch: session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let a1 = session.apply_batch(&b1).unwrap();
        let r1 = host_lot.apply_coop_batch(&a1, &mut session).unwrap();
        let (dlg_id, _) = r1.opened_dialog.expect("dialog opens");

        // Tick 2: Peer 2 switches 20 -> 30 -> 20 (back to original `pre_sel == Some(20)`!),
        // Peer 3 issues NO SelectPerson, and NO SetSpeed command is issued.
        let b2 = TickBatch {
            epoch: session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: vec![
                StampedCommand {
                    tick: Tick(2),
                    sequence: 0,
                    issuer: PlayerId(2),
                    command: Command::SelectPerson { sim_id: Some(30) },
                },
                StampedCommand {
                    tick: Tick(2),
                    sequence: 1,
                    issuer: PlayerId(2),
                    command: Command::SelectPerson { sim_id: Some(20) },
                },
            ],
        };
        let a2 = session.apply_batch(&b2).unwrap();
        let r2 = host_lot.apply_coop_batch(&a2, &mut session).unwrap();
        assert!(!r2.stepped);

        // Snapshot mid-dialog -> joiner must preserve `intervening_selections`.
        let snap = host_lot.coop_snapshot_bytes().unwrap();
        peer_lot
            .restore_coop_snapshot_verified(&snap, session.clone(), r2.state_fingerprint)
            .expect("mid-dialog snapshot restore with intervening_selections");

        // Tick 3: answer dialog -> tick replays Tree 4100 (rewriting Global 3 -> 30)
        // and runs `World::idle_speed(true)` (`globals[16] = 1000`, `globals[18] = 760`).
        let mut peer_session = session.clone();
        let b3 = TickBatch {
            epoch: session.epoch,
            tick: Tick(3),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: vec![StampedCommand {
                tick: Tick(3),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: dlg_id,
                    answer: sims_net::DialogAnswer {
                        status: 2,
                        bitmap_id: None,
                        text: None,
                    },
                },
            }],
        };
        let a3_h = session.apply_batch(&b3).unwrap();
        let a3_p = peer_session.apply_batch(&b3).unwrap();
        let r3_h = host_lot.apply_coop_batch(&a3_h, &mut session).unwrap();
        let r3_p = peer_lot.apply_coop_batch(&a3_p, &mut peer_session).unwrap();
        assert!(r3_h.stepped && r3_p.stepped);
        assert_eq!(r3_h.state_fingerprint, r3_p.state_fingerprint);
        assert_eq!(
            session.players[&PlayerId(2)].selected_sim,
            Some(20),
            "replayed script must NOT overwrite Peer 2's explicit intervening re-selection of Sim 20"
        );
        assert_eq!(
            session.players[&PlayerId(3)].selected_sim,
            Some(30),
            "replayed script MUST still update Peer 3 who issued no intervening SelectPerson"
        );
        assert_eq!(
            host_lot.world().globals[16],
            1000,
            "replay without SetSpeed must preserve residential idle-speed Global 16 (1000)"
        );
        assert_eq!(
            host_lot.world().globals[18],
            760,
            "replay without SetSpeed must preserve residential idle-speed return Global 18 (760)"
        );
    }

    #[test]
    fn command_callback_error_preserves_batch_tick_continuity() {
        let (program, catalog, mut world) = run_expr_world();
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        // Add indicator object 50 and occupy Sim 20's indicator slot (slots[2])
        // with object 40 so `Interpreter::select(Some(20))` faults cleanly.
        let mut ind = test_object(50, 0x2001, [-16, -16, 1]);
        ind.set_flags(SCHEDULER_READY, false);
        world.objects.insert(50, ind);
        world.indicators = [50, 0];
        world.objects.get_mut(&20).unwrap().slots = vec![
            sims_formats::saved_objects::Slot {
                unknown: 0,
                object: 0,
            },
            sims_formats::saved_objects::Slot {
                unknown: 0,
                object: 0,
            },
            sims_formats::saved_objects::Slot {
                unknown: 0,
                object: 40,
            },
        ];

        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        let mut session = two_player_session(Some(10), Some(20));
        lot.attach_coop_context(
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");

        // Tick 1: Host attempts to select Sim 20 -> indicator slot fault must be
        // returned as `Refused` (rolling back host selection to 10) WITHOUT
        // stranding `current_tick` behind lockstep!
        let b1 = TickBatch {
            epoch: session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: vec![StampedCommand {
                tick: Tick(1),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SelectPerson { sim_id: Some(20) },
            }],
        };
        let a1 = session.apply_batch(&b1).unwrap();
        let r1 = lot
            .apply_coop_batch(&a1, &mut session)
            .expect("batch 1 must complete instead of stranding tick continuity");
        assert!(matches!(
            r1.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert_eq!(
            session.players[&PlayerId(1)].selected_sim,
            Some(10),
            "failed host selection must roll back cleanly"
        );

        // Tick 2 must succeed cleanly with zero tick mismatch!
        let b2 = TickBatch {
            epoch: session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let a2 = session.apply_batch(&b2).unwrap();
        let r2 = lot
            .apply_coop_batch(&a2, &mut session)
            .expect("tick 2 must continue smoothly");
        assert_eq!(r2.tick, Tick(2));
    }

    #[test]
    fn failover_reconciliation_drops_unreachable_candidates_and_rejects_unbacked_epoch() {
        let (program, catalog, mut world) = run_expr_world();
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        let mut session = two_player_session(Some(10), Some(20));
        // Add Player 3; put unreachable Player 2 in Build mode (holding a pause!).
        session.players.get_mut(&PlayerId(2)).unwrap().mode = PlayerMode::Build;
        session.players.insert(
            PlayerId(3),
            sims_net::PerPlayerState {
                player_id: PlayerId(3),
                name: "Carol".to_string(),
                role: PlayerRole::Peer,
                mode: PlayerMode::Live,
                selected_sim: Some(30),
                camera_rotation: CameraRotation::EAST,
                endpoint_hint: None,
                transport_addr: None,
            },
        );
        let mut ctx =
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap());
        ctx.record_activity_owner(40, PlayerId(2));
        lot.attach_coop_context(ctx).expect("attach");

        // Unbacked future epoch (same host P1, epoch jumped to 99) -> MUST fail!
        let mut tampered_session = session.clone();
        tampered_session.epoch = sims_net::Epoch(99);
        let bad_batch = TickBatch {
            epoch: sims_net::Epoch(99),
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let bad_applied = tampered_session.apply_batch(&bad_batch).unwrap();
        assert!(matches!(
            lot.apply_coop_batch(&bad_applied, &mut tampered_session),
            Err(CoopError::Session(SessionError::EpochMismatch { .. }))
        ));

        // Real LockstepNode failover: promote Player 3 AND drop unreachable Player 2!
        session.promote_host(PlayerId(3)).expect("promote P3");
        session.players.remove(&PlayerId(2));
        assert!(!session.is_paused());

        let b1 = TickBatch {
            epoch: session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let a1 = session.apply_batch(&b1).unwrap();
        let r1 = lot.apply_coop_batch(&a1, &mut session).unwrap();
        assert!(
            r1.stepped,
            "simulation must unpause once unreachable Build-mode Player 2 is dropped"
        );
        assert!(
            !session.players.contains_key(&PlayerId(2)),
            "unreachable Player 2 must NOT be resurrected by VM failover reconciliation"
        );
        assert!(
            !lot.coop().unwrap().activity_owners.contains_key(&40),
            "activity_owners for unreachable Player 2 must be cleaned"
        );
    }

    #[test]
    fn player_joined_canonicalizes_invite_ticket_transport_addr() {
        let (program, catalog, mut world) = run_expr_world();
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        let mut session = SessionState::new("Host", None, SessionConfig::default());
        session.players.get_mut(&PlayerId(1)).unwrap().selected_sim = Some(10);
        lot.attach_coop_context(
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");

        // Build a valid InviteTicket string via `sims_net`? Check a synthetic
        // non-ticket hint with leading/trailing whitespace matches
        // `SessionState::apply_batch` bit-for-bit, AND verify a real `InviteTicket`
        // (encoded via a random keypair is unnecessary if we construct a valid
        // `simscoop1...` or test via `SessionState::new` parity).
        let raw_hint = "  mem:peer-2  ".to_string();
        let b1 = TickBatch {
            epoch: session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: vec![StampedCommand {
                tick: Tick(1),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::PlayerJoined {
                    player_id: PlayerId(2),
                    name: "Peer".to_string(),
                    selected_sim: Some(20),
                    camera_rotation: CameraRotation::NORTH,
                    endpoint_hint: Some(raw_hint.clone()),
                    transport_addr: None,
                },
            }],
        };
        let mut ref_session = session.clone();
        let _ = ref_session.apply_batch(&b1).unwrap();
        let a1 = session.apply_batch(&b1).unwrap();
        lot.apply_coop_batch(&a1, &mut session).unwrap();
        assert_eq!(
            session.players[&PlayerId(2)].transport_addr,
            ref_session.players[&PlayerId(2)].transport_addr,
            "VM join replay must match SessionState::apply_batch transport_addr bit-for-bit"
        );
    }

    #[test]
    fn raw_saved_restore_rejects_tutorial_parks_help_and_rejects_scop_v1() {
        let (mut program, catalog, mut world) = run_expr_world();
        // Add a Help System behavior using OPCODE_UI_EFFECT (34) on library 0.
        program.libraries.get_mut(&0).unwrap().behaviors.insert(
            4200,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 0,
                locals: 0,
                revision: 0,
                instructions: vec![Instruction {
                    opcode: OPCODE_UI_EFFECT,
                    on_true: 0xfe,
                    on_false: 0xff,
                    operands: [0; 8],
                }],
            },
        );
        // Object 40 is a non-person object backed by library 0 with READY set.
        {
            let obj40 = world.objects.get_mut(&40).unwrap();
            obj40.registry_word = Some(0);
            obj40.set_flags(SCHEDULER_READY, true);
            assert_ne!(obj40.flags() & SCHEDULER_READY, 0);
        }
        let mut raw_lot = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            Frames::parse("none").unwrap(),
        );
        let raw_help_bytes = raw_lot.save().unwrap().encode();

        // Also build a raw Saved tutorial lot (Global 26 == 1).
        raw_lot.world.globals[GLOBAL_TUTORIAL] = 1;
        let raw_tutorial_bytes = raw_lot.save().unwrap().encode();

        let mut target =
            synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        let session = two_player_session(Some(10), Some(20));

        // 1. Raw Saved tutorial lot must be rejected.
        assert!(
            target
                .restore_coop_snapshot(&raw_tutorial_bytes, session.clone())
                .is_err()
        );

        // 2. Raw Saved non-tutorial lot must succeed AND park Help System object 40!
        target
            .restore_coop_snapshot(&raw_help_bytes, session.clone())
            .expect("raw Saved restore");
        assert_eq!(
            target.world().objects[&40].flags() & SCHEDULER_READY,
            0,
            "raw Saved restore must deterministically park Help System controllers"
        );

        // 3. Old "SCOP" v1/v2 snapshot bytes must be rejected by v3 parser.
        for old_version in [1u32, 2u32] {
            let mut old_snap = target.coop_snapshot_bytes().unwrap();
            old_snap[4..8].copy_from_slice(&old_version.to_le_bytes());
            assert!(
                target
                    .restore_coop_snapshot(&old_snap, session.clone())
                    .is_err(),
                "SCOP v{old_version} must be rejected by v{COOP_SNAPSHOT_VERSION} parser"
            );
        }
    }

    #[test]
    fn coop_buy_build_enforces_catalog_prices_wall_styles_and_committed_placement() {
        let (program, catalog, mut world) = run_expr_world();
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        let mut session = two_player_session(Some(10), Some(20));
        session.players.get_mut(&PlayerId(1)).unwrap().mode = PlayerMode::Build;
        lot.attach_coop_context(
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");

        // 1. Unpriced built-in floor pattern (id 1) and wallpaper pattern (id 1)
        //    must be refused cleanly when BuildPrices lacks them, and PlaceWall
        //    styles 22 and 23 must be refused!
        let b1 = TickBatch {
            epoch: session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: vec![
                StampedCommand {
                    tick: Tick(1),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: Command::BuyBuild(BuyBuildEdit::SetFloorTile {
                        x: 5,
                        y: 5,
                        level: 1,
                        pattern: 1,
                    }),
                },
                StampedCommand {
                    tick: Tick(1),
                    sequence: 1,
                    issuer: PlayerId(1),
                    command: Command::BuyBuild(BuyBuildEdit::SetWallpaper {
                        x: 5,
                        y: 5,
                        level: 1,
                        side: 0,
                        pattern: 1,
                    }),
                },
                StampedCommand {
                    tick: Tick(1),
                    sequence: 2,
                    issuer: PlayerId(1),
                    command: Command::BuyBuild(BuyBuildEdit::PlaceWall {
                        x: 5,
                        y: 5,
                        level: 1,
                        style: 22,
                        pattern: 0,
                    }),
                },
                StampedCommand {
                    tick: Tick(1),
                    sequence: 3,
                    issuer: PlayerId(1),
                    command: Command::BuyBuild(BuyBuildEdit::PlaceWall {
                        x: 5,
                        y: 5,
                        level: 1,
                        style: 23,
                        pattern: 0,
                    }),
                },
            ],
        };
        let a1 = session.apply_batch(&b1).unwrap();
        let r1 = lot.apply_coop_batch(&a1, &mut session).unwrap();
        for (idx, (_, status)) in r1.command_results.iter().enumerate() {
            assert!(
                matches!(status, CoopCommandStatus::Refused(_)),
                "command {idx} should be refused, got {status:?}"
            );
        }

        // 2. Verify post-commit Buy placement validator rejects drifted facing/position/missing.
        let drifted_purchase = BuyPurchase {
            kind: crate::BuyActionKind::Buy,
            object: 40,
            guid: 0x2001,
            position: [160, 320, 1],
            facing: 4, // drifted from requested 2!
            container: None,
            price: 100,
            budget_category: 6,
            placed: true,
            before: None,
            after: None,
        };
        let mut world_check = lot.world().clone();
        assert!(
            verify_committed_buy_placement(
                &mut world_check,
                40,
                &drifted_purchase,
                [160, 320, 1],
                2,
                None,
                "Buy",
            )
            .is_err()
        );
    }

    #[test]
    fn coop_special_panel_freezes_resyncs_and_answers_in_lockstep() {
        let (mut program, catalog, mut world) = run_expr_world();
        // Object 40 executes Dialog kind 13 (MagicTownLotPicker) and records the
        // picked lot into MyData[0] when it returns True.
        program.libraries.get_mut(&0).unwrap().behaviors.insert(
            4100,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 1,
                locals: 0,
                revision: 0,
                instructions: vec![
                    // 0: Dialog kind 13 -> 1 on True, 2 on False
                    Instruction {
                        opcode: 36,
                        on_true: 1,
                        on_false: 2,
                        operands: [0, 0, 0, 0, 0, 13, 0, 0],
                    },
                    // 1: MyData[0] := Temp[0] -> 2
                    Instruction {
                        opcode: 2,
                        on_true: 2,
                        on_false: 2,
                        operands: [0, 0, 0, 0, 0, 5, 3, 8],
                    },
                    // 2: Sleep param[0] (yield)
                    Instruction {
                        opcode: 0,
                        on_true: 2,
                        on_false: 2,
                        operands: [0; 8],
                    },
                ],
            },
        );
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        {
            let obj40 = world.objects.get_mut(&40).unwrap();
            obj40.registry_word = Some(0);
            obj40.set_countdown(-1);
            obj40.set_flags(SCHEDULER_READY, true);
            obj40.stack.push(Frame {
                tree: 4100,
                node: 0,
                stack_object: 0,
                parameters: [1].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 4,
            });
        }

        let make_peer = || {
            let mut lot = synthetic_coop_lot(
                program.clone(),
                catalog.clone(),
                world.clone(),
                Frames::parse("none").unwrap(),
            );
            let session = two_player_session(Some(10), Some(20));
            lot.attach_coop_context(
                CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
            )
            .expect("attach");
            (lot, session)
        };

        let (mut host, mut host_session) = make_peer();
        let (mut peer, mut peer_session) = make_peer();

        // Batch 1: triggers Dialog kind 13 special panel -> opens & freezes tick!
        let b1 = TickBatch {
            epoch: host_session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let a1_h = host_session.apply_batch(&b1).unwrap();
        let r1_h = host.apply_coop_batch(&a1_h, &mut host_session).unwrap();
        let a1_p = peer_session.apply_batch(&b1).unwrap();
        let r1_p = peer.apply_coop_batch(&a1_p, &mut peer_session).unwrap();

        assert!(!r1_h.stepped);
        assert!(r1_h.opened_dialog.is_none());
        let (dialog_id, opened_shown) = r1_h
            .opened_special_panel
            .clone()
            .expect("tick 1 must open MagicTownLotPicker special panel");
        assert_eq!(
            opened_shown.request,
            SpecialPanelRequest::MagicTownLotPicker { via_blimp: false }
        );
        assert_eq!(r1_h.state_fingerprint, r1_p.state_fingerprint);
        assert!(host_session.open_dialogs.contains_key(&dialog_id));
        assert!(host.coop().unwrap().frozen_dialog.is_some());

        // Batch 2 (while special panel is open): gameplay commands are ignored and
        // SetFreeWill does NOT mutate pre-tick world.globals[30] before replay!
        let b2 = TickBatch {
            epoch: host_session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: vec![
                StampedCommand {
                    tick: Tick(2),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: Command::SetFreeWill { enabled: false },
                },
                StampedCommand {
                    tick: Tick(2),
                    sequence: 1,
                    issuer: PlayerId(2),
                    command: Command::SimActionPick {
                        sim_id: 20,
                        target_id: 40,
                        menu_index: 0,
                        joining: false,
                        args: [0; 4],
                    },
                },
            ],
        };
        let a2_h = host_session.apply_batch(&b2).unwrap();
        let r2_h = host.apply_coop_batch(&a2_h, &mut host_session).unwrap();
        let a2_p = peer_session.apply_batch(&b2).unwrap();
        let r2_p = peer.apply_coop_batch(&a2_p, &mut peer_session).unwrap();
        assert!(!r2_h.stepped);
        assert_eq!(r2_h.command_results[0].1, CoopCommandStatus::Applied);
        assert_eq!(
            r2_h.command_results[1].1,
            CoopCommandStatus::IgnoredWhileDialogPending
        );
        assert_eq!(
            host.world().globals[GLOBAL_FREE_WILL],
            1,
            "pre-tick Free Will must remain frozen while special panel waits"
        );
        assert_eq!(r2_h.state_fingerprint, r2_p.state_fingerprint);

        // Mid-wait snapshot + verified restore onto a joining peer!
        let snap = host
            .coop_snapshot_bytes()
            .expect("encode mid-panel snapshot");
        let host_fp = host.coop_state_fingerprint(&host_session);
        let mut joiner = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            Frames::parse("none").unwrap(),
        );
        let mut joiner_session = host_session.clone();
        joiner
            .restore_coop_snapshot_verified(&snap, joiner_session.clone(), host_fp)
            .expect("joiner must verify mid-special-panel snapshot bit-for-bit");
        assert_eq!(
            joiner.asking_special_panel().map(|a| &a.shown),
            Some(&opened_shown)
        );
        assert_eq!(
            joiner.coop().unwrap().active_special_panel,
            Some((dialog_id, opened_shown))
        );

        // Batch 3: wrong-variant answer is Refused (leaving panel open), then valid
        // special_panel_answer_command wins and replays tick 1 across all three peers!
        let b3 = TickBatch {
            epoch: host_session.epoch,
            tick: Tick(3),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: vec![
                StampedCommand {
                    tick: Tick(3),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: special_panel_answer_command(
                        dialog_id,
                        &SpecialPanelResponse::Dismissed,
                    ),
                },
                StampedCommand {
                    tick: Tick(3),
                    sequence: 1,
                    issuer: PlayerId(2),
                    command: special_panel_answer_command(
                        dialog_id,
                        &SpecialPanelResponse::Lot(Some(93)),
                    ),
                },
            ],
        };
        let a3_h = host_session.apply_batch(&b3).unwrap();
        let r3_h = host.apply_coop_batch(&a3_h, &mut host_session).unwrap();
        let a3_p = peer_session.apply_batch(&b3).unwrap();
        let r3_p = peer.apply_coop_batch(&a3_p, &mut peer_session).unwrap();
        let a3_j = joiner_session.apply_batch(&b3).unwrap();
        let r3_j = joiner.apply_coop_batch(&a3_j, &mut joiner_session).unwrap();

        assert!(matches!(
            r3_h.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert_eq!(
            r3_h.command_results[1].1,
            CoopCommandStatus::DialogAnswered {
                dialog_id,
                winner: PlayerId(2),
            }
        );
        assert!(r3_h.stepped);
        assert_eq!(host.special_panels().magic_lot, 93);
        assert_eq!(
            host.world().globals[GLOBAL_FREE_WILL],
            0,
            "intervening SetFreeWill must apply after replay completes"
        );
        assert_eq!(r3_h.state_fingerprint, r3_p.state_fingerprint);
        assert_eq!(r3_h.state_fingerprint, r3_j.state_fingerprint);

        // Batch 4: object 40 reads magic_lot = 93 into MyData[0] and clears slot!
        let b4 = TickBatch {
            epoch: host_session.epoch,
            tick: Tick(4),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let a4_h = host_session.apply_batch(&b4).unwrap();
        let r4_h = host.apply_coop_batch(&a4_h, &mut host_session).unwrap();
        let a4_j = joiner_session.apply_batch(&b4).unwrap();
        let r4_j = joiner.apply_coop_batch(&a4_j, &mut joiner_session).unwrap();
        assert_eq!(host.world().objects[&40].data[0], 93);
        assert_eq!(joiner.world().objects[&40].data[0], 93);
        assert_eq!(r4_h.state_fingerprint, r4_j.state_fingerprint);
    }

    #[test]
    fn lot_mixed_dialog_and_special_panel_double_wait_guards_and_headless_book() {
        let (mut program, catalog, mut world) = run_expr_world();
        program.labels_hold_no_token = true;
        {
            let lib = program.libraries.get_mut(&0).unwrap();
            lib.definitions.insert(1, [0; 108]);
            lib.definitions.insert(4, [0; 108]);
        }
        // Object 10 (person): inline Spellbook (kind 12) then ordinary Dialog (kind 0).
        program.libraries.get_mut(&0).unwrap().behaviors.insert(
            4101,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 1,
                locals: 0,
                revision: 0,
                instructions: vec![
                    Instruction {
                        opcode: 36,
                        on_true: 1,
                        on_false: 1,
                        operands: [0, 0, 0, 0, 0, 12, 0, 0],
                    },
                    Instruction {
                        opcode: 36,
                        on_true: 2,
                        on_false: 2,
                        operands: [0, 0, 0, 0, 0, 1, 0, 0],
                    },
                    Instruction {
                        opcode: 0,
                        on_true: 2,
                        on_false: 2,
                        operands: [0; 8],
                    },
                ],
            },
        );
        // Object 40: Dialog kind 13 (MagicTownLotPicker).
        program.libraries.get_mut(&0).unwrap().behaviors.insert(
            4102,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 1,
                locals: 0,
                revision: 0,
                instructions: vec![
                    Instruction {
                        opcode: 36,
                        on_true: 1,
                        on_false: 1,
                        operands: [0, 0, 0, 0, 0, 13, 0, 0],
                    },
                    Instruction {
                        opcode: 0,
                        on_true: 1,
                        on_false: 1,
                        operands: [0; 8],
                    },
                ],
            },
        );
        world
            .objects
            .insert(41, test_object(41, 0x2001, [160, 320, 1]));
        world.order.push(41);
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        {
            let obj40 = world.objects.get_mut(&40).unwrap();
            obj40.registry_word = Some(0);
            obj40.set_countdown(-1);
            obj40.set_flags(SCHEDULER_READY, true);
            obj40.stack.push(Frame {
                tree: 4101,
                node: 0,
                stack_object: 0,
                parameters: [1].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 4,
            });
        }
        {
            let obj41 = world.objects.get_mut(&41).unwrap();
            obj41.registry_word = Some(0);
            obj41.set_countdown(-1);
            obj41.set_flags(SCHEDULER_READY, true);
            obj41.stack.push(Frame {
                tree: 4102,
                node: 0,
                stack_object: 0,
                parameters: [1].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 4,
            });
        }

        // 1. Headless mode (`asks = false`): queued `Lot(Some(93))` MUST NOT be consumed
        //    by the preceding Spellbook (kind 12); the book auto-dismisses and kind 13
        //    receives `Lot(Some(93))` on the same tick!
        let mut headless = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            Frames::parse("none").unwrap(),
        );
        headless.player = Answers::choices(&[2]);
        headless
            .queue_special_panel_responses(&[SpecialPanelResponse::Lot(Some(93))])
            .unwrap();
        let u_headless = headless
            .step()
            .expect("headless step must complete cleanly");
        assert_eq!(
            u_headless.special_panels_answered,
            vec![
                (
                    SpecialPanelRequest::SpellBook { caller: None },
                    SpecialPanelResponse::Dismissed
                ),
                (
                    SpecialPanelRequest::MagicTownLotPicker { via_blimp: false },
                    SpecialPanelResponse::Lot(Some(93))
                ),
            ]
        );
        assert_eq!(headless.special_panels().magic_lot, 93);

        // 2. Interactive mode (`wait_for_answers`): tick 1 waits THREE times
        //    (wait #1: inline Spellbook from object 40, wait #2: ordinary dialog
        //    from object 40, wait #3: special panel kind 13 from object 41) across
        //    rollback, v9 save/restore, and build/travel pending-input guards!
        let mut interactive = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            Frames::parse("none").unwrap(),
        );
        interactive.wait_for_answers();

        // Wait #1: inline Spellbook (kind 12).
        assert_eq!(
            interactive.step().unwrap_err(),
            StepError::Asking { tick: 1 }
        );
        assert!(interactive.asking().is_none());
        assert_eq!(
            interactive
                .asking_special_panel()
                .expect("first wait must be inline Spellbook")
                .shown
                .request,
            SpecialPanelRequest::SpellBook { caller: None }
        );
        interactive
            .answer_special_panel(SpecialPanelResponse::Dismissed)
            .unwrap();

        // Wait #2: ordinary dialog (kind 0).
        assert_eq!(
            interactive.step().unwrap_err(),
            StepError::Asking { tick: 1 }
        );
        assert!(interactive.asking().is_some());
        assert!(interactive.asking_special_panel().is_none());

        // Answer ordinary dialog #2 -> replaying tick 1 now pauses at Wait #3 (special panel kind 13)!
        interactive.answer(2).unwrap();
        assert_eq!(
            interactive.step().unwrap_err(),
            StepError::Asking { tick: 1 }
        );
        assert!(interactive.asking().is_none());
        let sp = interactive
            .asking_special_panel()
            .expect("third wait in same tick must be MagicTownLotPicker");
        assert_eq!(
            sp.shown.request,
            SpecialPanelRequest::MagicTownLotPicker { via_blimp: false }
        );

        // Verify Build commit and Travel depart/return are blocked while special panel waits!
        assert!(matches!(
            interactive.build_commit_roof(&crate::build::RoofPlan {
                before_raw: None,
                before: crate::build::RoofState::default(),
                after: crate::build::RoofState::default(),
                valid: true,
            }),
            Err(OrderError::Asking)
        ));
        let db_path = std::env::temp_dir().join(format!(
            "sims-vm-special-panel-guard-{}.redb",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&db_path);
        struct TempDbGuard(std::path::PathBuf);
        impl Drop for TempDbGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let _db_guard = TempDbGuard(db_path.clone());
        let dummy_store = sims_sim::neighborhood_store::NeighborhoodStore::open(&db_path).unwrap();
        assert!(matches!(
            crate::travel::depart_to_destination(
                std::path::Path::new("."),
                &dummy_store,
                "UserData",
                &mut interactive,
                &crate::travel::TravelRequest::downtown(21, 0x1001),
            ),
            Err(crate::travel::TravelError::Lot(msg)) if msg.contains("special panel")
        ));
        let dummy_session = crate::travel::TravelSession {
            store_id: dummy_store.store_id(),
            neighborhood_id: "UserData".to_owned(),
            instance_id: 1,
            trip_id: 1,
            home_house: 5,
            home_family: 1,
            destination_house: 21,
            destination: crate::travel::TravelDestination::Downtown,
            transport: crate::travel::TravelTransport::DowntownCab,
            accommodation: crate::travel::VacationAccommodation::None,
            fare_paid: 50,
            departure_ticks: 0,
            departure_world_ticks: 0,
            departure_clock: (8, 0, 0),
            funds_before_fare: 1000,
            funds_at_arrival: 950,
            magic_coins_at_arrival: 0,
            leader_guid: 0x1001,
            travelers: Vec::new(),
        };
        assert!(matches!(
            crate::travel::return_from_destination(
                std::path::Path::new("."),
                &dummy_store,
                &dummy_session,
                &mut interactive,
                &[],
                Frames::parse("none").unwrap(),
            ),
            Err(crate::travel::TravelError::Lot(msg)) if msg.contains("special panel")
        ));

        // Save/restore v9 mid-second-wait and verify replay reproduces wait #2 & converges!
        let saved_bytes = interactive
            .save()
            .expect("v9 save mid-second-wait")
            .encode();
        let decoded = Saved::decode(&saved_bytes).expect("decode v9 save");
        let mut restored =
            synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        restored.wait_for_answers();
        restored.restore(decoded).unwrap();
        assert_eq!(restored.step().unwrap_err(), StepError::Asking { tick: 1 });
        assert_eq!(
            restored.asking_special_panel().unwrap().shown.request,
            SpecialPanelRequest::MagicTownLotPicker { via_blimp: false }
        );

        interactive
            .answer_special_panel(SpecialPanelResponse::Lot(Some(93)))
            .unwrap();
        restored
            .answer_special_panel(SpecialPanelResponse::Lot(Some(93)))
            .unwrap();
        let u_live = interactive.step().unwrap();
        let u_restored = restored.step().unwrap();
        assert_eq!(
            u_live.special_panels_answered,
            u_restored.special_panels_answered
        );
        assert_eq!(interactive.world().hash(), restored.world().hash());
        assert_eq!(interactive.world().hash(), headless.world().hash());
    }

    #[test]
    fn a_pending_indicator_refresh_counts_in_the_fingerprint_and_lot_compare() {
        // A fame write that leaves the word as it was still queues a star
        // refresh (0x444962), which the next draw acts on.
        let (program, catalog, world) = run_expr_world();
        let lot_a = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            Frames::default(),
        );
        let mut lot_b = synthetic_coop_lot(program, catalog, world, Frames::default());
        lot_b.world.indicator_queues.queue_star(1);
        assert_eq!(lot_a.world().hash(), lot_b.world().hash());
        assert_ne!(lot_a.coop_world_hash(), lot_b.coop_world_hash());
        assert!(!crate::both_ways::same_lot(lot_a.world(), lot_b.world()));
    }

    #[test]
    fn coop_fingerprint_covers_family_flags_and_refuses_local_cheats() {
        let (program, catalog, world) = run_expr_world();
        let mut lot_a = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            Frames::default(),
        );
        let mut lot_b = synthetic_coop_lot(program, catalog, world, Frames::default());
        assert_eq!(lot_a.coop_world_hash(), lot_b.coop_world_hash());

        // Different family_flags must produce distinct coop_world_hash while
        // preserving identical World::hash().
        lot_b.world.family_flags.insert(5, 0x1);
        assert_eq!(lot_a.world().hash(), lot_b.world().hash());
        assert_ne!(lot_a.coop_world_hash(), lot_b.coop_world_hash());

        // Attach a co-op context and verify local cheats and local camera/animator
        // mutations are refused so peers cannot desynchronize between batches.
        let session = SessionState::new("Host", None, SessionConfig::default());
        lot_a.attach_coop(session).unwrap();
        assert!(matches!(lot_a.add_funds(1000), Err(OrderError::Refused(_))));
        assert!(matches!(lot_a.set_hour(12), Err(OrderError::Refused(_))));
        assert!(matches!(lot_a.rotate_view(1), Err(OrderError::Refused(_))));
        assert!(matches!(lot_a.rotate_view(0), Err(OrderError::Refused(_))));
        assert!(matches!(
            lot_a.refresh_visible_people(),
            Err(OrderError::Refused(_))
        ));
    }

    #[test]
    fn coop_interpreter_ignores_local_nonzero_low_pointer_checks() {
        let (mut program, catalog, mut world) = run_expr_world();
        // Tree 4100 (args = 1, locals = 4):
        //   node 0: Expression `Local[1] == 0` (on_true: 2, on_false: 1)
        //   node 1: Expression `Temp[0] := 77` -> node 2
        //   node 2: Sleep(Parameter[0]) -> node 2
        // On frame offset 0 with 1 parameter, `local[1]` sits at
        // `(0 + 8 + 1 + 1) % 4 == 2` (`PointerHalf::Low`), which traps unless
        // the single-player override `nonzero_low_pointer_checks` is active.
        program.libraries.get_mut(&0).unwrap().behaviors.insert(
            4100,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 1,
                locals: 4,
                revision: 0,
                instructions: vec![
                    Instruction {
                        opcode: 2,
                        on_true: 2,
                        on_false: 1,
                        operands: [1, 0, 0, 0, 0, 2, 25, 7],
                    },
                    Instruction {
                        opcode: 2,
                        on_true: 2,
                        on_false: 2,
                        operands: [0, 0, 77, 0, 0, 5, 8, 7],
                    },
                    Instruction {
                        opcode: 0,
                        on_true: 2,
                        on_false: 2,
                        operands: [0; 8],
                    },
                ],
            },
        );
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        {
            let obj40 = world.objects.get_mut(&40).unwrap();
            obj40.registry_word = Some(0);
            obj40.set_countdown(-1);
            obj40.set_flags(SCHEDULER_READY, true);
            obj40.stack = vec![Frame {
                tree: 4100,
                node: 0,
                stack_object: 0,
                parameters: [10].into(),
                locals: [0; 4].into(),
                primitive_state: 0,
                code_owner_type: 4,
            }];
        }
        world.frame_storage.insert(
            40,
            sims_sim::FrameStorage {
                offsets: vec![0],
                unknown: [(0, 1)].into(),
                ..Default::default()
            },
        );

        let no_frames = Frames::parse("none").unwrap();
        let mut sp = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            no_frames.clone(),
        );
        sp.set_nonzero_low_pointer_checks([(40, 4100, 0)].into());
        sp.step()
            .expect("single-player step should honor explicit nonzero_low_pointer_checks");
        assert_eq!(sp.world().objects[&40].temps[0], 77);

        // In lockstep co-op, both command (`coop_interpreter`) and tick
        // (`apply_coop_batch -> step_in`) interpreters must ignore local
        // replay overrides so peers with differing local overrides never diverge.
        let mut peer_with_override = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            no_frames.clone(),
        );
        peer_with_override.set_nonzero_low_pointer_checks([(40, 4100, 0)].into());
        let mut peer_without_override = synthetic_coop_lot(program, catalog, world, no_frames);

        let sounds = RefCell::new(Vec::new());
        let names = RefCell::new(BTreeMap::new());
        let coop_ctx = RefCell::new(CoopVmContext::new(SessionState::new(
            "Host",
            None,
            SessionConfig::default(),
        )));
        assert!(
            peer_with_override
                .coop_interpreter(&sounds, &names, &coop_ctx)
                .nonzero_low_pointer_checks
                .is_none(),
            "lockstep co-op command interpreter must ignore unshared single-player replay overrides"
        );

        let mut session_a = SessionState::new("Host", None, SessionConfig::default());
        let mut session_b = session_a.clone();
        peer_with_override.attach_coop(session_a.clone()).unwrap();
        peer_without_override
            .attach_coop(session_b.clone())
            .unwrap();
        let batch = sims_net::TickBatch {
            epoch: session_a.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let applied_a = session_a.apply_batch(&batch).unwrap();
        let applied_b = session_b.apply_batch(&batch).unwrap();
        let res_a = peer_with_override.apply_coop_batch(&applied_a, &mut session_a);
        let res_b = peer_without_override.apply_coop_batch(&applied_b, &mut session_b);
        assert!(
            res_a.is_err() && res_b.is_err(),
            "lockstep co-op tick must ignore local replay overrides and fault identically on both peers"
        );
        assert_eq!(
            peer_with_override.coop_world_hash(),
            peer_without_override.coop_world_hash()
        );
    }

    #[test]
    fn coop_fingerprint_agrees_across_case_varied_catalog_filenames() {
        struct ScratchDir(std::path::PathBuf);
        impl ScratchDir {
            fn new(tag: &str) -> Self {
                use std::sync::atomic::{AtomicU64, Ordering};
                static SEQ: AtomicU64 = AtomicU64::new(0);
                let n = SEQ.fetch_add(1, Ordering::Relaxed);
                let dir = std::env::temp_dir().join(format!(
                    "sims-vm-coop-case-{tag}-{}-{n}",
                    std::process::id()
                ));
                std::fs::create_dir_all(&dir).unwrap();
                Self(dir)
            }
            fn write(&self, rel: &str, bytes: &[u8]) {
                let path = self.0.join(rel);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).unwrap();
                }
                std::fs::write(path, bytes).unwrap();
            }
        }
        impl Drop for ScratchDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let mut empty_iff =
            b"IFF FILE 2.5:TYPE FOLLOWED BY SIZE\0 JAMIE DOORNBOS & MAXIS 1996\0".to_vec();
        empty_iff.resize(64, 0);
        let cmx = b"// Synthetic CMX\nversion 300\n0\n1\ncustom_suit\n0\n0\n1\nROOT\nxskin-c-ROOT-BODY\n0\n0\n0\n";
        let peer_a = ScratchDir::new("upper");
        let peer_b = ScratchDir::new("lower");
        peer_a.write("GameData/Global/Global.iff", &empty_iff);
        peer_b.write("GameData/Global/Global.iff", &empty_iff);
        peer_a.write("GameData/Skins/Custom.cmx", cmx);
        peer_b.write("GameData/Skins/custom.cmx", cmx);

        let manifest_a =
            sims_net::manifest::FileManifest::from_directory(&peer_a.0, |_| true).unwrap();
        let manifest_b =
            sims_net::manifest::FileManifest::from_directory(&peer_b.0, |_| true).unwrap();
        assert_eq!(
            manifest_a.digest(),
            manifest_b.digest(),
            "case-varied installs must pass the co-op manifest check"
        );

        let install_a = sims_content::Install {
            root: peer_a.0.clone(),
            layout: sims_content::Layout::Cd,
            expansions: sims_content::Expansions(0),
        };
        let install_b = sims_content::Install {
            root: peer_b.0.clone(),
            layout: sims_content::Layout::Cd,
            expansions: sims_content::Expansions(0),
        };
        let index_a = sims_content::Index::build(&install_a).unwrap();
        let index_b = sims_content::Index::build(&install_b).unwrap();
        let empty_cat = sims_content::Catalog::build(&index_a).unwrap();
        let people_a = sims_content::People::load(&install_a, &index_a, &empty_cat, []).unwrap();
        let people_b = sims_content::People::load(&install_b, &index_b, &empty_cat, []).unwrap();

        let (program, catalog, world) = run_expr_world();
        let mut lot_a = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            Frames::default(),
        );
        let mut lot_b = synthetic_coop_lot(program, catalog, world, Frames::default());

        let cat_a = match crate::people::resolve_suit(&people_a, &mut lot_a.world, "custom_suit") {
            crate::people::ResolvedSuit::Found(_, cat) => cat,
            other => panic!("expected peer A suit to resolve, got {other:?}"),
        };
        let cat_b = match crate::people::resolve_suit(&people_b, &mut lot_b.world, "custom_suit") {
            crate::people::ResolvedSuit::Found(_, cat) => cat,
            other => panic!("expected peer B suit to resolve, got {other:?}"),
        };
        assert_eq!(cat_a.as_deref(), Some("gamedata/skins/custom.cmx"));
        assert_eq!(cat_a, cat_b);

        for (lot, cat) in [(&mut lot_a, cat_a), (&mut lot_b, cat_b)] {
            let mut outfit = sims_sim::PersonOutfit::new();
            outfit.initialized = true;
            let order = outfit.next_order();
            outfit.body = Some(sims_sim::BoundSlot {
                suit: "custom_suit".into(),
                texture: String::new(),
                has_head: Some(false),
                order,
                catalog: cat,
            });
            lot.world.person_outfits.insert(1, outfit);
        }
        assert_eq!(
            lot_a.coop_world_hash(),
            lot_b.coop_world_hash(),
            "case-varied catalog filenames must produce identical co-op fingerprints"
        );
    }

    #[test]
    fn coop_fingerprint_covers_animator_offsets_and_persists_across_saved_round_trip() {
        let (program, catalog, world) = run_expr_world();
        let lot_a = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            Frames::default(),
        );
        let mut lot_b = synthetic_coop_lot(program, catalog, world, Frames::default());
        let mut animator = sims_sim::animator::LOADED;
        animator.position = [160.0, 240.0, 0.0].map(sims_core::F32::from_f32);
        lot_b.world.animators.insert(1, animator.clone());
        let mut lot_c = synthetic_coop_lot(
            lot_a.program.clone(),
            lot_a.catalog.clone(),
            lot_b.world.clone(),
            Frames::default(),
        );
        assert_eq!(lot_b.coop_world_hash(), lot_c.coop_world_hash());

        // Setting a non-zero container-slot placement offset leaves `World::hash()`
        // (SNAPSHOT_FORMAT 32) unchanged while changing `coop_world_hash()`.
        let offset = [40.0, -32.0, 0.0].map(sims_core::F32::from_f32);
        lot_c.world.animators.get_mut(&1).unwrap().offset = offset;
        assert_eq!(lot_b.world().hash(), lot_c.world().hash());
        assert_ne!(lot_b.coop_world_hash(), lot_c.coop_world_hash());
        assert!(!crate::both_ways::same_lot(lot_b.world(), lot_c.world()));

        // Saved v16 round-trip preserves the offset and reproduces the exact fingerprint.
        let bytes = lot_c.save().unwrap().encode();
        let decoded = Saved::decode(&bytes).unwrap();
        assert_eq!(decoded.world.animators[&1].offset, offset);
        let restored = synthetic_coop_lot(
            lot_a.program.clone(),
            lot_a.catalog.clone(),
            decoded.world,
            Frames::default(),
        );
        assert_eq!(restored.coop_world_hash(), lot_c.coop_world_hash());
    }

    #[test]
    fn v15_save_reconstructs_seated_container_slot_offsets_on_lot_restore() {
        for (facing, expected) in [(0i16, [40.0f32, -32.0, 0.0]), (2, [32.0, 40.0, 0.0])] {
            let mut lib = crate::Library::default();
            let mut def = [0i16; crate::DEFINITION_WORDS];
            def[20] = 1; // SLOT chunk ID
            lib.definitions.insert(1, def);
            lib.slots.insert(
                1,
                vec![sims_formats::execution::Slot {
                    kind: 0,
                    offset: [40.0, -32.0, 0.0],
                    standing: 1,
                    sitting: 0,
                    ground: 0,
                    flags: 0,
                    snap_target: -1,
                    proximity: [0; 3],
                    max_size: 0,
                    unknown: 0,
                    gradient: 0.0,
                    height: 0,
                    facing: 0,
                    resolution: 0,
                }],
            );
            let program = Program {
                global: 0,
                semi_globals: BTreeMap::new(),
                libraries: BTreeMap::from([(1, lib)]),
                careers: None,
                career_texts_end: false,
                labels_hold_no_token: false,
                zoning: BTreeMap::new(),
                animations: Default::default(),
                people: Default::default(),
                icon_frames: Default::default(),
                wardrobe: None,
                ordered_wardrobe: None,
                characters: Default::default(),
                character_files: Default::default(),
                expansions: 0,
            };
            let catalog = Catalog {
                global: 0,
                objects: vec![sims_content::Object {
                    guid: 0x5555,
                    resource: 1,
                    chunk: 1,
                    kind: 4,
                    master: 0,
                }],
                by_guid: BTreeMap::from([(0x5555, 0)]),
                semi_globals: BTreeMap::new(),
                diagnostics: Vec::new(),
            };
            let empty_interaction = sims_formats::saved_objects::Interaction {
                join: 0,
                uid: 0,
                caller: 0,
                target: 0,
                icon: 0,
                table_index: 0,
                args: [0; 4],
                priority: 0,
                action: 0,
                attenuation: 0.0,
                flags: 0,
            };
            let mut world = World::empty();
            world.size = 64;
            let mut container = sims_sim::Object {
                id: 1,
                guid: 0x5555,
                footprint: [0; 4],
                position: [160, 240, 1],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: [0; 8].into(),
                data: vec![0; 72],
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: Vec::new(),
                relationship_flag: -1,
                relationships: Vec::new(),
                slots: vec![
                    sims_formats::saved_objects::Slot {
                        object: 0,
                        unknown: 0,
                    },
                    sims_formats::saved_objects::Slot {
                        object: 2,
                        unknown: 0,
                    },
                ],
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: None,
                registry_word: None,
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            };
            container.data[1] = facing;
            let mut person_obj = container.clone();
            person_obj.id = 2;
            person_obj.guid = 0x6666;
            person_obj.slots.clear();
            person_obj.data[1] = 0;
            person_obj.data[2] = 1; // container 1
            person_obj.data[3] = 0; // slot 0
            person_obj.person = Some(Box::new(sims_formats::saved_objects::Person {
                animation_events: 0,
                engaged: 0,
                appearance: Default::default(),
                accessories: Vec::new(),
                animations: Default::default(),
                routing_state: 3,
                floats: [0.0; 9],
                previous_motives: [0.0; 16],
                motives: [0.0; 16],
                data: vec![0; 88],
                routing_frames: 0,
                active: empty_interaction.clone(),
                last: empty_interaction,
                queue: Vec::new(),
                object_uses: Vec::new(),
                motive_deltas: Vec::new(),
            }));
            world.objects.insert(1, container);
            world.objects.insert(2, person_obj);
            let mut animator = sims_sim::animator::LOADED;
            animator.position = [160.0, 240.0, 0.0].map(sims_core::F32::from_f32);
            world.animators.insert(2, animator);

            let mut lot = synthetic_coop_lot(program, catalog, world, Frames::default());
            let v15_bytes = lot.save().unwrap().encode_as_v15_for_test();
            // Decode + re-encode once before restoring to ensure the legacy
            // marker survives intermediate re-encoding.
            let migrated = Saved::decode(&v15_bytes).unwrap();
            let reencoded = Saved::decode_strict(&migrated.encode()).unwrap();
            lot.restore(reencoded).unwrap();
            assert_eq!(
                lot.world().animators[&2].offset,
                expected.map(sims_core::F32::from_f32),
                "facing {facing}"
            );

            // Reset-loaded seated person with a legacy `HeldPose` and either an
            // absent animator or an unplaced (`[UNSET; 3]`) animator: legacy
            // backfill seeds/updates `animators[&2].offset` and folds the
            // offset into `held_poses[&2].position` strictly once.
            for absent_animator in [true, false] {
                let mut held_world = lot.world().clone();
                held_world.animators.clear();
                if !absent_animator {
                    held_world.animators.insert(2, sims_sim::animator::LOADED);
                }
                let base_held_pos = [160.0f32, 240.0, 0.0].map(sims_core::F32::from_f32);
                held_world.held_poses.insert(
                    2,
                    sims_sim::animator::HeldPose {
                        layers: Vec::new(),
                        position: base_held_pos,
                    },
                );
                let saved_held = lot.save().unwrap().with_world(held_world);
                let v15_held_bytes = saved_held.encode_as_v15_for_test();
                let reencoded_held =
                    Saved::decode_strict(&Saved::decode(&v15_held_bytes).unwrap().encode())
                        .unwrap();
                lot.restore(reencoded_held).unwrap();
                let expected_off = expected.map(sims_core::F32::from_f32);
                let expected_held_pos =
                    [160.0 + expected[0], 240.0 + expected[1], 0.0 + expected[2]]
                        .map(sims_core::F32::from_f32);
                assert_eq!(
                    lot.world().animators[&2].offset,
                    expected_off,
                    "facing {facing}, absent_animator {absent_animator}"
                );
                assert_eq!(
                    lot.world().held_poses[&2].position,
                    expected_held_pos,
                    "facing {facing}, absent_animator {absent_animator}"
                );
                // Re-saving as v16 and restoring again must NOT fold a second time.
                let v16_again = Saved::decode_strict(&lot.save().unwrap().encode()).unwrap();
                lot.restore(v16_again).unwrap();
                assert_eq!(
                    lot.world().held_poses[&2].position,
                    expected_held_pos,
                    "v16 round-trip must not double-fold held pose"
                );
                assert_eq!(lot.world().animators[&2].offset, expected_off);
            }
        }
    }

    #[test]
    fn detach_coop_during_blocking_dialog_defers_manual_pause_mode_and_survives_failed_restore() {
        use sims_sim::Dialog;

        for (manual_pause, committed_buy, answer_before_detach) in [
            (true, true, false),
            (false, true, false),
            (true, false, true),
        ] {
            let (mut program, catalog, mut world) = run_expr_world();
            for chunk in 1..=4 {
                program
                    .libraries
                    .get_mut(&0)
                    .unwrap()
                    .definitions
                    .insert(chunk, [0; crate::DEFINITION_WORDS]);
            }
            for obj in world.objects.values_mut() {
                obj.set_flags(SCHEDULER_READY, false);
            }
            world.dialogs.records.push(Dialog {
                caller: 40,
                operands: [0, 0, 0, 0, 0, 1, 0, 0],
                status: 0,
            });

            let mut lot =
                synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
            let mut session = two_player_session(Some(10), Some(20));
            let ctx =
                CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap());
            lot.attach_coop_context(ctx).expect("attach");

            // Tick 1 opens the blocking dialog and freezes the VM on pre-tick state.
            let b1 = TickBatch {
                epoch: session.epoch,
                tick: Tick(1),
                pacing_hint_ms: 0,
                host_fingerprint: None,
                stamped_command_seqs: BTreeMap::new(),
                stamped_focus_acquire_seqs: BTreeMap::new(),
                commands: Vec::new(),
            };
            let a1 = session.apply_batch(&b1).unwrap();
            let r1 = lot.apply_coop_batch(&a1, &mut session).unwrap();
            assert!(!r1.stepped);
            let (dlg_id, _) = r1.opened_dialog.expect("blocking dialog opens");
            assert!(lot.asking().is_some());

            // Capture a valid snapshot blob while attached so we can later test
            // a failed snapshot restore (bad fingerprint) after detach.
            let snap_bytes = lot.coop_snapshot_bytes().expect("capture snapshot");
            let snap_session = session.clone();

            // Tick 2 commits manual pause, optional Buy switch, and optional
            // dialog answer while the blocking dialog keeps VM sync deferred.
            let mut cmds = Vec::new();
            let mut seq = 0u32;
            if manual_pause {
                cmds.push(StampedCommand {
                    tick: Tick(2),
                    sequence: seq,
                    issuer: PlayerId(1),
                    command: Command::SetPaused { paused: true },
                });
                seq += 1;
            }
            if committed_buy {
                cmds.push(StampedCommand {
                    tick: Tick(2),
                    sequence: seq,
                    issuer: PlayerId(1),
                    command: Command::SetMode {
                        mode: PlayerMode::Buy,
                    },
                });
                seq += 1;
            }
            if answer_before_detach {
                cmds.push(StampedCommand {
                    tick: Tick(2),
                    sequence: seq,
                    issuer: PlayerId(1),
                    command: Command::AnswerBlockingDialog {
                        dialog_id: dlg_id,
                        answer: DialogAnswer {
                            status: 2,
                            bitmap_id: None,
                            text: None,
                        },
                    },
                });
            }
            let b2 = TickBatch {
                epoch: session.epoch,
                tick: Tick(2),
                pacing_hint_ms: 0,
                host_fingerprint: None,
                stamped_command_seqs: BTreeMap::new(),
                stamped_focus_acquire_seqs: BTreeMap::new(),
                commands: cmds,
            };
            let a2 = session.apply_batch(&b2).unwrap();
            let _ = lot.apply_coop_batch(&a2, &mut session).unwrap();
            assert_eq!(session.time.explicit_pause, manual_pause);
            assert_eq!(lot.mode(), PanelMode::Live);
            assert!(
                !lot.world().paused(),
                "global 17 must remain deferred while blocking dialog waits"
            );

            // Detach co-op carrying the local player's committed mode.
            let local_mode = Some(if committed_buy {
                PanelMode::Buy
            } else {
                PanelMode::Live
            });
            let _ = lot.detach_coop_with_local_mode(local_mode);
            assert!(lot.coop().is_none());
            assert!(
                !lot.world().paused(),
                "pre-tick world must stay unpaused so offline dialog replay executes"
            );
            assert_eq!(lot.has_answered_dialog(), answer_before_detach);

            // A failed rejoin snapshot restore (mismatched fingerprint) must
            // roll back cleanly WITHOUT erasing `deferred_offline_sync`.
            let bad_fp = StateFingerprint([0xEE; 32]);
            assert!(
                lot.restore_coop_snapshot_verified(&snap_bytes, snap_session, bad_fp)
                    .is_err(),
                "mismatched fingerprint must fail and roll back"
            );
            assert!(lot.coop().is_none());

            // Saving and restoring before the interrupted dialog tick replays
            // must preserve `deferred_offline_sync` (both manual pause and mode).
            let pre_replay_saved = lot.save().expect("save before deferred replay").encode();
            lot.restore(
                crate::boot::save::Saved::decode(&pre_replay_saved)
                    .expect("decode pre-replay save"),
            )
            .expect("restore pre-replay save");
            assert_eq!(lot.has_answered_dialog(), answer_before_detach);
            assert!(!lot.world().paused());

            // Answer offline (if not already answered in co-op) and replay the
            // interrupted tick: deferred mode + manual pause must apply cleanly.
            if !answer_before_detach {
                // Restoring a save taken while `asking()` starts before the
                // asking tick, so stepping once re-opens the dialog (leaving
                // `deferred_offline_sync` intact) before answering.
                assert!(matches!(
                    lot.step(),
                    Err(crate::boot::StepError::Asking { .. })
                ));
                lot.answer(crate::Answer {
                    status: 2,
                    bitmap_id: None,
                    text: None,
                })
                .expect("answer dialog offline");
            }
            assert!(lot.has_answered_dialog());
            let ticks_before = lot.ticks();
            lot.step().expect("replay answered dialog tick offline");
            assert!(!lot.has_answered_dialog());
            assert_eq!(
                lot.ticks(),
                ticks_before + 1,
                "answered dialog tick must replay cleanly offline"
            );
            assert_eq!(
                lot.world().paused(),
                manual_pause,
                "deferred manual pause={manual_pause} must apply right after dialog replay"
            );
            assert_eq!(
                lot.mode(),
                if committed_buy {
                    PanelMode::Buy
                } else {
                    PanelMode::Live
                },
                "deferred local mode (buy={committed_buy}) must apply right after dialog replay"
            );
            // Lot must now accept offline mode changes (no `OrderError::Asking`).
            lot.set_mode(PanelMode::Live)
                .expect("lot must be ready after answered dialog replay");
        }
    }

    #[test]
    fn coop_refuses_buy_and_build_mode_during_active_fire() {
        let (program, catalog, mut world) = run_expr_world();
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        world.fires.push(777);
        let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        let mut session = two_player_session(Some(10), Some(20));
        lot.attach_coop_context(
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");

        let batch = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![
                StampedCommand {
                    tick: Tick(1),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: Command::SetMode {
                        mode: PlayerMode::Buy,
                    },
                },
                StampedCommand {
                    tick: Tick(1),
                    sequence: 1,
                    issuer: PlayerId(2),
                    command: Command::SetMode {
                        mode: PlayerMode::Build,
                    },
                },
                StampedCommand {
                    tick: Tick(1),
                    sequence: 2,
                    issuer: PlayerId(1),
                    command: Command::BuyBuild(BuyBuildEdit::SellObject { object_id: 10 }),
                },
                StampedCommand {
                    tick: Tick(1),
                    sequence: 3,
                    issuer: PlayerId(1),
                    command: Command::SetMode {
                        mode: PlayerMode::Live,
                    },
                },
            ],
        };
        let applied = session.apply_batch(&batch).expect("apply batch");
        let report = lot
            .apply_coop_batch(&applied, &mut session)
            .expect("step batch");
        assert!(matches!(
            report.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert!(matches!(
            report.command_results[1].1,
            CoopCommandStatus::Refused(_)
        ));
        assert!(matches!(
            report.command_results[2].1,
            CoopCommandStatus::Refused(_)
        ));
        assert_eq!(report.command_results[3].1, CoopCommandStatus::Applied);
        assert_eq!(lot.mode(), PanelMode::Live);
        assert_eq!(session.players[&PlayerId(1)].mode, PlayerMode::Live);
        assert_eq!(session.players[&PlayerId(2)].mode, PlayerMode::Live);

        // Once fires clear, entering Buy mode succeeds immediately.
        lot.world.fires.clear();
        let batch2 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(2),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetMode {
                    mode: PlayerMode::Buy,
                },
            }],
        };
        let applied2 = session.apply_batch(&batch2).expect("apply batch 2");
        let report2 = lot
            .apply_coop_batch(&applied2, &mut session)
            .expect("step batch 2");
        assert_eq!(report2.command_results[0].1, CoopCommandStatus::Applied);
        assert_eq!(lot.mode(), PanelMode::Buy);
        assert_eq!(session.players[&PlayerId(1)].mode, PlayerMode::Buy);
    }

    #[test]
    fn coop_emergency_clears_stale_build_pause_on_attach_restore_and_public_lot_api() {
        let (program, catalog, mut world) = run_expr_world();
        for obj in world.objects.values_mut() {
            obj.set_flags(SCHEDULER_READY, false);
        }
        world.fires.push(777);

        // Public `Lot` API refuses Buy/Build mode and Build commits during an
        // active emergency while still allowing `PanelMode::Live`.
        let mut plain_lot = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            Frames::parse("none").unwrap(),
        );
        assert!(matches!(
            plain_lot.set_mode(PanelMode::Buy),
            Err(OrderError::Refused(_))
        ));
        assert!(matches!(
            plain_lot.set_mode(PanelMode::Build),
            Err(OrderError::Refused(_))
        ));
        assert!(matches!(
            plain_lot.build_commit_wall(&crate::WallPlan {
                level: 0,
                wall_changes: Vec::new(),
                floor_changes: Vec::new(),
                net_cost: 0,
                valid: true,
                affordable: true,
                removed_objects: Vec::new(),
            }),
            Err(OrderError::Refused(_))
        ));
        assert!(plain_lot.set_mode(PanelMode::Live).is_ok());

        // Existing Buy/Build cursor mutation methods must also refuse while an
        // emergency is active (so a cursor created before a fire cannot mutate
        // the lot while the fire is burning).
        let mut buy_cursor = crate::BuyCursor {
            cursor: 100,
            held: 40,
            guid: 0x2001,
            price: 0,
            budget_category: 6,
            facing_offset: 0,
            keep_buying: false,
            valid: true,
            position: [160, 320, 1],
            container: None,
            origin: None,
            placed_via_override: false,
            token: 1,
        };
        assert!(matches!(
            plain_lot.buy_move(&mut buy_cursor, [176, 320], 1),
            Err(OrderError::Refused(_))
        ));
        assert!(matches!(
            plain_lot.buy_turn(&mut buy_cursor, 1),
            Err(OrderError::Refused(_))
        ));
        assert!(matches!(
            plain_lot.buy_rotate(&mut buy_cursor, 2),
            Err(OrderError::Refused(_))
        ));
        assert!(matches!(
            plain_lot.buy_hide(&mut buy_cursor),
            Err(OrderError::Refused(_))
        ));
        assert!(matches!(
            plain_lot.buy_recheck(&mut buy_cursor, 1),
            Err(OrderError::Refused(_))
        ));
        assert!(matches!(
            plain_lot.buy_put_if_fits(&mut buy_cursor, 1),
            Err(OrderError::Refused(_))
        ));
        let mut wall_cursor = crate::WallCursor {
            id: 101,
            mode: 0,
            facing: 0,
            position: [160, 320, 1],
            token: 1,
        };
        assert!(matches!(
            plain_lot.build_cursor_move(&mut wall_cursor, [176, 320, 1], None, None),
            Err(OrderError::Refused(_))
        ));
        assert!(matches!(
            plain_lot.build_cursor_hide(&mut wall_cursor),
            Err(OrderError::Refused(_))
        ));

        // `clear_load_emergencies()` must refuse to clear emergencies on an
        // occupied lot (or any lot after boot ticks have elapsed).
        assert!(
            !plain_lot.clear_load_emergencies(),
            "occupied residential lot must not clear active fire registry"
        );
        assert!(plain_lot.has_active_emergency());
        assert!(matches!(
            plain_lot.set_mode(PanelMode::Build),
            Err(OrderError::Refused(_))
        ));

        // Attaching a session where a player is already in `PlayerMode::Build`
        // over an active fire must deterministically clear Build mode back to
        // Live so an empty lockstep batch advances instead of staying paused.
        let mut lot = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            world.clone(),
            Frames::parse("none").unwrap(),
        );
        let mut session = two_player_session(Some(10), Some(20));
        session.players.get_mut(&PlayerId(1)).unwrap().mode = PlayerMode::Build;
        lot.attach_coop_context(
            CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
        )
        .expect("attach");
        assert_eq!(lot.mode(), PanelMode::Live);

        let empty_b1 = TickBatch {
            epoch: session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let a1 = session.apply_batch(&empty_b1).expect("apply empty batch 1");
        let r1 = lot
            .apply_coop_batch(&a1, &mut session)
            .expect("step empty batch 1");
        assert!(
            r1.stepped,
            "empty batch must step once emergency clears Build pause"
        );
        assert_eq!(lot.mode(), PanelMode::Live);
        assert_eq!(session.players[&PlayerId(1)].mode, PlayerMode::Live);
        assert!(!session.is_paused());

        // Restoring a verified snapshot carrying an active fire alongside a
        // stale Build session mode must NOT mutate state after fingerprint
        // verification (keeping host and peer fingerprints identical), and the
        // next empty lockstep batch must drop Build -> Live and step on both.
        let mut build_world = world.clone();
        build_world.globals[19] = 1; // saved in Build mode with active fire
        let raw_saved = plain_lot
            .save()
            .unwrap()
            .with_world(build_world.clone())
            .encode();
        let mut host_session = two_player_session(Some(10), Some(20));
        host_session.players.get_mut(&PlayerId(1)).unwrap().mode = PlayerMode::Build;
        let mut host_lot = synthetic_coop_lot(
            program.clone(),
            catalog.clone(),
            build_world,
            Frames::parse("none").unwrap(),
        );
        host_lot
            .restore_coop_snapshot(&raw_saved, host_session.clone())
            .expect("restore host snapshot");
        host_lot.coop.as_mut().unwrap().frames = Frames::parse("none").unwrap();
        let host_snap = host_lot
            .coop_snapshot_bytes()
            .expect("encode host co-op snapshot");
        let host_fp = host_lot.coop_state_fingerprint(&host_session);

        let mut peer_session = host_session.clone();
        let mut peer_lot =
            synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
        peer_lot
            .restore_coop_snapshot_verified(&host_snap, peer_session.clone(), host_fp)
            .expect("verified restore preserves exact host fingerprint");
        assert_eq!(
            peer_lot.coop_state_fingerprint(&peer_session),
            host_fp,
            "verified restore must keep host and peer fingerprints identical"
        );

        let empty_b2 = TickBatch {
            epoch: host_session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let a2_h = host_session
            .apply_batch(&empty_b2)
            .expect("apply empty batch 2 on host");
        let a2_p = peer_session
            .apply_batch(&empty_b2)
            .expect("apply empty batch 2 on peer");
        let r2_h = host_lot
            .apply_coop_batch(&a2_h, &mut host_session)
            .expect("step empty batch 2 on host");
        let r2_p = peer_lot
            .apply_coop_batch(&a2_p, &mut peer_session)
            .expect("step empty batch 2 on peer");
        assert!(r2_h.stepped);
        assert!(r2_p.stepped);
        assert_eq!(host_lot.mode(), PanelMode::Live);
        assert_eq!(peer_lot.mode(), PanelMode::Live);
        assert_eq!(host_session.players[&PlayerId(1)].mode, PlayerMode::Live);
        assert_eq!(peer_session.players[&PlayerId(1)].mode, PlayerMode::Live);
        assert_eq!(
            host_lot.coop_state_fingerprint(&host_session),
            peer_lot.coop_state_fingerprint(&peer_session),
            "host and peer must stay in lockstep after emergency clears Build"
        );
    }

    #[test]
    fn coop_suspended_fire_dialog_refuses_build_and_advances_after_answer() {
        use sims_sim::Dialog;

        let build_fire_dialog_lot = || {
            let (mut program, catalog, mut world) = run_expr_world();
            // Tree 4100: `Generic Sims Call 10` (register fire on self) then
            // `Sleep` so object 40 registers an emergency in the same tick a
            // blocking Yes/No dialog opens.
            let lib_data = program.libraries.get_mut(&0).unwrap();
            lib_data.behaviors.insert(
                4100,
                Behavior {
                    format: 0x8002,
                    kind: 0,
                    args: 1,
                    locals: 0,
                    revision: 0,
                    instructions: vec![
                        Instruction {
                            opcode: 1,
                            on_true: 1,
                            on_false: 1,
                            operands: [10, 0, 0, 0, 0, 0, 0, 0],
                        },
                        Instruction {
                            opcode: 0,
                            on_true: 1,
                            on_false: 1,
                            operands: [0; 8],
                        },
                    ],
                },
            );
            for chunk in 1..=4 {
                lib_data
                    .definitions
                    .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
            }
            for obj in world.objects.values_mut() {
                obj.registry_word = Some(0);
                obj.set_flags(SCHEDULER_READY, false);
            }
            {
                let obj40 = world.objects.get_mut(&40).unwrap();
                obj40.registry_word = Some(0);
                obj40.set_countdown(-1);
                obj40.set_flags(SCHEDULER_READY, true);
                obj40.stack.push(Frame {
                    tree: 4100,
                    node: 0,
                    stack_object: 40,
                    parameters: [5].into(),
                    locals: Default::default(),
                    primitive_state: 0,
                    code_owner_type: 4,
                });
            }
            // Pending modal Yes/No dialog on object 40 in the same tick.
            world.dialogs.records.push(Dialog {
                caller: 40,
                operands: [0, 0, 0, 0, 0, 1, 0, 0],
                status: 0,
            });
            let mut lot =
                synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
            let mut session = two_player_session(Some(10), Some(20));
            lot.attach_coop_context(
                CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
            )
            .expect("attach");
            let b1 = TickBatch {
                epoch: session.epoch,
                tick: Tick(1),
                pacing_hint_ms: 0,
                host_fingerprint: None,
                stamped_command_seqs: BTreeMap::new(),
                stamped_focus_acquire_seqs: BTreeMap::new(),
                commands: Vec::new(),
            };
            let a1 = session.apply_batch(&b1).expect("apply tick 1");
            let r1 = lot
                .apply_coop_batch(&a1, &mut session)
                .expect("step tick 1");
            assert!(!r1.stepped);
            let (dlg_id, _) = r1.opened_dialog.expect("blocking dialog opens");
            assert!(
                lot.world().fires.is_empty(),
                "rolled-back world should not yet contain the fire"
            );
            assert!(
                lot.has_active_emergency(),
                "suspended asking tick must report active emergency"
            );
            // Even on an unoccupied unzoned destination lot (family 0, lot 21)
            // with `ticks == 0`, `clear_load_emergencies()` must refuse while
            // a suspended dialog tick holds an active emergency.
            {
                let saved_g9 = lot.world.globals[9];
                let saved_g10 = lot.world.globals[10];
                lot.world.globals[9] = 0;
                lot.world.globals[10] = 21;
                assert!(
                    !lot.clear_load_emergencies(),
                    "clear_load_emergencies must not erase an emergency from a suspended first tick"
                );
                assert!(lot.has_active_emergency());
                lot.world.globals[9] = saved_g9;
                lot.world.globals[10] = saved_g10;
            }
            assert!(matches!(
                lot.set_mode(PanelMode::Build),
                Err(OrderError::Asking | OrderError::Refused(_))
            ));
            (lot, session, dlg_id)
        };

        // Case 1 & 2: `SetMode(Build)` before or after `AnswerBlockingDialog`
        // in the same tick batch.
        for build_before_answer in [true, false] {
            let (mut lot, mut session, dlg_id) = build_fire_dialog_lot();
            let build_cmd = Command::SetMode {
                mode: PlayerMode::Build,
            };
            let answer_cmd = Command::AnswerBlockingDialog {
                dialog_id: dlg_id,
                answer: sims_net::DialogAnswer {
                    status: 2,
                    bitmap_id: None,
                    text: None,
                },
            };
            let commands = if build_before_answer {
                vec![
                    StampedCommand {
                        tick: Tick(2),
                        sequence: 0,
                        issuer: PlayerId(1),
                        command: build_cmd,
                    },
                    StampedCommand {
                        tick: Tick(2),
                        sequence: 1,
                        issuer: PlayerId(1),
                        command: answer_cmd,
                    },
                ]
            } else {
                vec![
                    StampedCommand {
                        tick: Tick(2),
                        sequence: 0,
                        issuer: PlayerId(1),
                        command: answer_cmd,
                    },
                    StampedCommand {
                        tick: Tick(2),
                        sequence: 1,
                        issuer: PlayerId(1),
                        command: build_cmd,
                    },
                ]
            };
            let b2 = TickBatch {
                stamped_command_seqs: BTreeMap::new(),
                stamped_focus_acquire_seqs: BTreeMap::new(),
                epoch: session.epoch,
                tick: Tick(2),
                pacing_hint_ms: 0,
                host_fingerprint: None,
                commands,
            };
            let a2 = session.apply_batch(&b2).expect("apply tick 2");
            let r2 = lot
                .apply_coop_batch(&a2, &mut session)
                .expect("step tick 2");
            let build_idx = if build_before_answer { 0 } else { 1 };
            let answer_idx = if build_before_answer { 1 } else { 0 };
            assert!(
                matches!(
                    r2.command_results[build_idx].1,
                    CoopCommandStatus::Refused(_)
                ),
                "SetMode(Build) must be refused during suspended fire tick (build_before_answer={build_before_answer})"
            );
            assert!(
                matches!(
                    r2.command_results[answer_idx].1,
                    CoopCommandStatus::DialogAnswered { .. }
                ),
                "AnswerBlockingDialog must succeed (build_before_answer={build_before_answer})"
            );
            assert!(
                r2.stepped,
                "tick must advance once dialog is answered (build_before_answer={build_before_answer})"
            );
            assert_eq!(lot.mode(), PanelMode::Live);
            assert_eq!(session.players[&PlayerId(1)].mode, PlayerMode::Live);
            assert!(!session.is_paused());
            assert!(
                lot.world().fires.contains(&40),
                "replayed fire registration must commit into world.fires"
            );
        }

        // Case 3: `SetPaused(true)` + `AnswerBlockingDialog` defers replay to a
        // later tick; `SetMode(Build)` sent while paused waiting to replay must
        // be ignored so unpausing still replays and commits the fire.
        let (mut lot, mut session, dlg_id) = build_fire_dialog_lot();
        let b2 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![
                StampedCommand {
                    tick: Tick(2),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: Command::SetPaused { paused: true },
                },
                StampedCommand {
                    tick: Tick(2),
                    sequence: 1,
                    issuer: PlayerId(1),
                    command: Command::AnswerBlockingDialog {
                        dialog_id: dlg_id,
                        answer: sims_net::DialogAnswer {
                            status: 2,
                            bitmap_id: None,
                            text: None,
                        },
                    },
                },
            ],
        };
        let a2 = session.apply_batch(&b2).expect("apply tick 2");
        let r2 = lot
            .apply_coop_batch(&a2, &mut session)
            .expect("step tick 2");
        assert!(!r2.stepped, "explicit pause defers replay");
        assert!(matches!(
            r2.command_results[1].1,
            CoopCommandStatus::DialogAnswered { .. }
        ));
        assert!(
            lot.has_active_emergency(),
            "answered fire tick must keep emergency active until replay commits"
        );

        // Restoring a co-op snapshot taken while paused after answering the
        // fire dialog must reconstruct `answered_emergency` on the peer so
        // both host and peer report `has_active_emergency() == true`, keep
        // identical fingerprints, and both return `Refused(_)` for Build.
        let host_snap = lot.coop_snapshot_bytes().expect("paused answered snap");
        let host_fp = lot.coop_state_fingerprint(&session);
        let (mut peer_lot, _, _) = build_fire_dialog_lot();
        let mut peer_session = session.clone();
        peer_lot
            .restore_coop_snapshot_verified(&host_snap, peer_session.clone(), host_fp)
            .expect("verified restore of paused answered fire tick");
        assert!(
            peer_lot.has_active_emergency(),
            "restored peer must preserve emergency lock before replay"
        );
        assert_eq!(
            peer_lot.coop_state_fingerprint(&peer_session),
            host_fp,
            "restored peer fingerprint must match host"
        );

        let b3 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: session.epoch,
            tick: Tick(3),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(3),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetMode {
                    mode: PlayerMode::Build,
                },
            }],
        };
        let a3 = session.apply_batch(&b3).expect("apply tick 3");
        let a3_p = peer_session.apply_batch(&b3).expect("apply tick 3 on peer");
        let r3 = lot
            .apply_coop_batch(&a3, &mut session)
            .expect("step tick 3");
        let r3_p = peer_lot
            .apply_coop_batch(&a3_p, &mut peer_session)
            .expect("step tick 3 on peer");
        assert!(matches!(
            r3.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert!(matches!(
            r3_p.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert_eq!(session.players[&PlayerId(1)].mode, PlayerMode::Live);
        assert_eq!(peer_session.players[&PlayerId(1)].mode, PlayerMode::Live);
        assert_eq!(
            lot.coop_state_fingerprint(&session),
            peer_lot.coop_state_fingerprint(&peer_session)
        );

        let b4 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: session.epoch,
            tick: Tick(4),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(4),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetPaused { paused: false },
            }],
        };
        let a4 = session.apply_batch(&b4).expect("apply tick 4");
        let a4_p = peer_session.apply_batch(&b4).expect("apply tick 4 on peer");
        let r4 = lot
            .apply_coop_batch(&a4, &mut session)
            .expect("step tick 4");
        let r4_p = peer_lot
            .apply_coop_batch(&a4_p, &mut peer_session)
            .expect("step tick 4 on peer");
        assert!(r4.stepped, "unpausing must replay the answered fire tick");
        assert!(r4_p.stepped, "unpausing must replay on peer");
        assert_eq!(lot.mode(), PanelMode::Live);
        assert_eq!(peer_lot.mode(), PanelMode::Live);
        assert!(lot.world().fires.contains(&40));
        assert!(peer_lot.world().fires.contains(&40));
        assert_eq!(
            lot.coop_state_fingerprint(&session),
            peer_lot.coop_state_fingerprint(&peer_session)
        );

        // Case 4 (Round 6): script registers a fire (GSC 10), opens an inline
        // special panel (Dialog kind 12), then UNREGISTERS the fire
        // (GSC 11) before sleeping. After pausing and answering the panel, a
        // restored peer must probe the prompt state (BEFORE GSC 11 runs) so
        // both host and peer report `has_active_emergency() == true`, keep
        // matching fingerprints, and both return `Refused(_)` for Build until
        // unpausing replays GSC 11 and clears the fire.
        let build_special_panel_fire_clear_lot = || {
            let (mut program, catalog, mut world) = run_expr_world();
            let lib_data = program.libraries.get_mut(&0).unwrap();
            lib_data.behaviors.insert(
                4101,
                Behavior {
                    format: 0x8002,
                    kind: 0,
                    args: 1,
                    locals: 0,
                    revision: 0,
                    instructions: vec![
                        // 0: GSC 10 (register fire on self)
                        Instruction {
                            opcode: 1,
                            on_true: 1,
                            on_false: 1,
                            operands: [10, 0, 0, 0, 0, 0, 0, 0],
                        },
                        // 1: Dialog kind 12 (inline special panel)
                        Instruction {
                            opcode: 36,
                            on_true: 2,
                            on_false: 2,
                            operands: [0, 0, 0, 0, 0, 12, 0, 0],
                        },
                        // 2: GSC 11 (unregister fire on self)
                        Instruction {
                            opcode: 1,
                            on_true: 3,
                            on_false: 3,
                            operands: [11, 0, 0, 0, 0, 0, 0, 0],
                        },
                        // 3: Sleep
                        Instruction {
                            opcode: 0,
                            on_true: 3,
                            on_false: 3,
                            operands: [0; 8],
                        },
                    ],
                },
            );
            for chunk in 1..=4 {
                lib_data
                    .definitions
                    .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
            }
            for obj in world.objects.values_mut() {
                obj.registry_word = Some(0);
                obj.set_flags(SCHEDULER_READY, false);
            }
            {
                let obj40 = world.objects.get_mut(&40).unwrap();
                obj40.registry_word = Some(0);
                obj40.set_countdown(-1);
                obj40.set_flags(SCHEDULER_READY, true);
                obj40.stack.push(Frame {
                    tree: 4101,
                    node: 0,
                    stack_object: 40,
                    parameters: [5].into(),
                    locals: Default::default(),
                    primitive_state: 0,
                    code_owner_type: 4,
                });
            }
            let mut lot =
                synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
            let session = two_player_session(Some(10), Some(20));
            lot.attach_coop_context(
                CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
            )
            .expect("attach");
            (lot, session)
        };
        let (mut sp_host, mut sp_session) = build_special_panel_fire_clear_lot();
        let (mut sp_peer, _) = build_special_panel_fire_clear_lot();
        let sp_b1 = TickBatch {
            epoch: sp_session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let sp_a1 = sp_session.apply_batch(&sp_b1).expect("sp tick 1");
        let sp_r1 = sp_host
            .apply_coop_batch(&sp_a1, &mut sp_session)
            .expect("sp step 1");
        let (sp_dlg_id, _) = sp_r1
            .opened_special_panel
            .expect("inline special panel opens");
        assert!(sp_host.has_active_emergency());

        let sp_b2 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: sp_session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![
                StampedCommand {
                    tick: Tick(2),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: Command::SetPaused { paused: true },
                },
                StampedCommand {
                    tick: Tick(2),
                    sequence: 1,
                    issuer: PlayerId(1),
                    command: Command::AnswerBlockingDialog {
                        dialog_id: sp_dlg_id,
                        answer: special_panel_response_to_dialog_answer(
                            &crate::SpecialPanelResponse::Dismissed,
                        ),
                    },
                },
            ],
        };
        let sp_a2 = sp_session.apply_batch(&sp_b2).expect("sp tick 2");
        let sp_r2 = sp_host
            .apply_coop_batch(&sp_a2, &mut sp_session)
            .expect("sp step 2");
        assert!(!sp_r2.stepped);
        assert!(sp_host.has_active_emergency());

        let sp_snap = sp_host.coop_snapshot_bytes().expect("sp paused snap");
        let sp_fp = sp_host.coop_state_fingerprint(&sp_session);
        let mut sp_peer_session = sp_session.clone();
        sp_peer
            .restore_coop_snapshot_verified(&sp_snap, sp_peer_session.clone(), sp_fp)
            .expect("sp verified restore");
        assert!(
            sp_peer.has_active_emergency(),
            "restored peer must reconstruct prompt-time emergency even when replay later unregisters the fire"
        );

        let sp_b3 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: sp_session.epoch,
            tick: Tick(3),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(3),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetMode {
                    mode: PlayerMode::Build,
                },
            }],
        };
        let sp_a3_h = sp_session.apply_batch(&sp_b3).expect("sp tick 3 h");
        let sp_a3_p = sp_peer_session.apply_batch(&sp_b3).expect("sp tick 3 p");
        let sp_r3_h = sp_host
            .apply_coop_batch(&sp_a3_h, &mut sp_session)
            .expect("sp step 3 h");
        let sp_r3_p = sp_peer
            .apply_coop_batch(&sp_a3_p, &mut sp_peer_session)
            .expect("sp step 3 p");
        assert!(matches!(
            sp_r3_h.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert!(matches!(
            sp_r3_p.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert_eq!(
            sp_host.coop_state_fingerprint(&sp_session),
            sp_peer.coop_state_fingerprint(&sp_peer_session)
        );

        let sp_b4 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: sp_session.epoch,
            tick: Tick(4),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(4),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetPaused { paused: false },
            }],
        };
        let sp_a4_h = sp_session.apply_batch(&sp_b4).expect("sp tick 4 h");
        let sp_a4_p = sp_peer_session.apply_batch(&sp_b4).expect("sp tick 4 p");
        let sp_r4_h = sp_host
            .apply_coop_batch(&sp_a4_h, &mut sp_session)
            .expect("sp step 4 h");
        let sp_r4_p = sp_peer
            .apply_coop_batch(&sp_a4_p, &mut sp_peer_session)
            .expect("sp step 4 p");
        assert!(sp_r4_h.stepped);
        assert!(sp_r4_p.stepped);
        assert!(sp_host.world().fires.is_empty());
        assert!(sp_peer.world().fires.is_empty());
        assert!(!sp_host.has_active_emergency());
        assert!(!sp_peer.has_active_emergency());
        assert_eq!(
            sp_host.coop_state_fingerprint(&sp_session),
            sp_peer.coop_state_fingerprint(&sp_peer_session)
        );

        // Case 5 (Round 7): mixed prompts in a single tick — (5a) an inline
        // special panel (Dialog kind 12) answered BEFORE `GSC 10` (register fire),
        // followed in the same tick by an ordinary blocking dialog, AND (5b)
        // an ordinary blocking dialog answered BEFORE a `CallNeighbor` special
        // panel in the same tick with fire active. Restoring a paused snapshot
        // after both prompts are answered must probe the exact LAST prompt
        // (checking drained `player` & `special_panel_responses` before
        // rollback), never measuring the earlier prompt.
        let build_mixed_panel_then_dialog_lot = || {
            let (mut program, catalog, mut world) = run_expr_world();
            program.labels_hold_no_token = true;
            let lib_data = program.libraries.get_mut(&0).unwrap();
            lib_data.behaviors.insert(
                4102,
                Behavior {
                    format: 0x8002,
                    kind: 0,
                    args: 1,
                    locals: 0,
                    revision: 0,
                    instructions: vec![
                        // 0: Inline special panel (Dialog kind 12, before fire)
                        Instruction {
                            opcode: 36,
                            on_true: 1,
                            on_false: 1,
                            operands: [0, 0, 0, 0, 0, 12, 0, 0],
                        },
                        // 1: GSC 10 (register fire on self)
                        Instruction {
                            opcode: 1,
                            on_true: 2,
                            on_false: 2,
                            operands: [10, 0, 0, 0, 0, 0, 0, 0],
                        },
                        // 2: Sleep
                        Instruction {
                            opcode: 0,
                            on_true: 2,
                            on_false: 2,
                            operands: [0; 8],
                        },
                    ],
                },
            );
            for chunk in 1..=4 {
                lib_data
                    .definitions
                    .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
            }
            for obj in world.objects.values_mut() {
                obj.registry_word = Some(0);
                obj.set_flags(SCHEDULER_READY, false);
            }
            {
                let obj40 = world.objects.get_mut(&40).unwrap();
                obj40.registry_word = Some(0);
                obj40.set_countdown(-1);
                obj40.set_flags(SCHEDULER_READY, true);
                obj40.stack.push(Frame {
                    tree: 4102,
                    node: 0,
                    stack_object: 40,
                    parameters: [5].into(),
                    locals: Default::default(),
                    primitive_state: 0,
                    code_owner_type: 4,
                });
            }
            // Ordinary blocking Yes/No dialog shown at end-of-update AFTER
            // `GSC 10` in the same tick.
            world.dialogs.records.push(Dialog {
                caller: 40,
                operands: [0, 0, 0, 0, 0, 1, 0, 0],
                status: 0,
            });
            let mut lot =
                synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
            let session = two_player_session(Some(10), Some(20));
            lot.attach_coop_context(
                CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
            )
            .expect("attach");
            (lot, session)
        };
        let (mut mx_host, mut mx_session) = build_mixed_panel_then_dialog_lot();
        let (mut mx_peer, _) = build_mixed_panel_then_dialog_lot();
        let mx_b1 = TickBatch {
            epoch: mx_session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let mx_a1 = mx_session.apply_batch(&mx_b1).expect("mx tick 1");
        let mx_r1 = mx_host
            .apply_coop_batch(&mx_a1, &mut mx_session)
            .expect("mx step 1");
        let (mx_sp_id, _) = mx_r1
            .opened_special_panel
            .expect("inline special panel opens first");
        assert!(
            !mx_host.has_active_emergency(),
            "fire has not registered yet at the earlier special panel"
        );
        let mx_b2 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: mx_session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(2),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: mx_sp_id,
                    answer: special_panel_response_to_dialog_answer(
                        &crate::SpecialPanelResponse::Dismissed,
                    ),
                },
            }],
        };
        let mx_a2 = mx_session.apply_batch(&mx_b2).expect("mx tick 2");
        let mx_r2 = mx_host
            .apply_coop_batch(&mx_a2, &mut mx_session)
            .expect("mx step 2");
        let (mx_dlg1, mx_shown1) = mx_r2
            .opened_dialog
            .expect("ordinary dialog opens after GSC 10 fire");
        assert!(mx_host.has_active_emergency());
        let mx_b3 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: mx_session.epoch,
            tick: Tick(3),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![
                StampedCommand {
                    tick: Tick(3),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: Command::SetPaused { paused: true },
                },
                StampedCommand {
                    tick: Tick(3),
                    sequence: 1,
                    issuer: PlayerId(1),
                    command: Command::AnswerBlockingDialog {
                        dialog_id: mx_dlg1,
                        answer: DialogAnswer {
                            status: mx_shown1.answers[0],
                            bitmap_id: None,
                            text: None,
                        },
                    },
                },
            ],
        };
        let mx_a3 = mx_session.apply_batch(&mx_b3).expect("mx tick 3");
        let mx_r3 = mx_host
            .apply_coop_batch(&mx_a3, &mut mx_session)
            .expect("mx step 3");
        assert!(!mx_r3.stepped);
        assert!(mx_host.has_active_emergency());
        let mx_snap = mx_host.coop_snapshot_bytes().expect("mx snap");
        let mx_fp = mx_host.coop_state_fingerprint(&mx_session);
        let mut mx_peer_session = mx_session.clone();
        mx_peer
            .restore_coop_snapshot_verified(&mx_snap, mx_peer_session.clone(), mx_fp)
            .expect("mx verified restore");
        assert!(
            mx_peer.has_active_emergency(),
            "mixed special panel + fire + ordinary dialog restore must probe the ordinary dialog, not the earlier fire-free special panel"
        );
        let mx_b4 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: mx_session.epoch,
            tick: Tick(4),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(4),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetMode {
                    mode: PlayerMode::Build,
                },
            }],
        };
        let mx_a4_h = mx_session.apply_batch(&mx_b4).expect("mx tick 4 h");
        let mx_a4_p = mx_peer_session.apply_batch(&mx_b4).expect("mx tick 4 p");
        let mx_r4_h = mx_host
            .apply_coop_batch(&mx_a4_h, &mut mx_session)
            .expect("mx step 4 h");
        let mx_r4_p = mx_peer
            .apply_coop_batch(&mx_a4_p, &mut mx_peer_session)
            .expect("mx step 4 p");
        assert!(matches!(
            mx_r4_h.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert!(matches!(
            mx_r4_p.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert_eq!(
            mx_host.coop_state_fingerprint(&mx_session),
            mx_peer.coop_state_fingerprint(&mx_peer_session)
        );

        // Case 5b (Round 7): ordinary blocking dialog answered BEFORE a
        // `CallNeighbor` special panel in the same tick (`GSC 10` fire active).
        // Withholding the panel response drains `self.player` to empty before
        // `Stop::AsksSpecialPanel`, so `probe_answered_emergency` takes the
        // first branch without rolling back to the ordinary dialog.
        let build_dialog_then_panel_lot = || {
            let (mut program, catalog, mut world) = run_expr_world();
            program.labels_hold_no_token = true;
            let lib_data = program.libraries.get_mut(&0).unwrap();
            lib_data.behaviors.insert(
                4104,
                Behavior {
                    format: 0x8002,
                    kind: 0,
                    args: 0,
                    locals: 0,
                    revision: 0,
                    instructions: vec![
                        // 0: GSC 10 (register fire on self)
                        Instruction {
                            opcode: 1,
                            on_true: 1,
                            on_false: 1,
                            operands: [10, 0, 0, 0, 0, 0, 0, 0],
                        },
                        // 1: Sleep
                        Instruction {
                            opcode: 0,
                            on_true: 1,
                            on_false: 1,
                            operands: [0; 8],
                        },
                    ],
                },
            );
            for chunk in 1..=4 {
                lib_data
                    .definitions
                    .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
            }
            for obj in world.objects.values_mut() {
                obj.registry_word = Some(0);
                obj.set_flags(SCHEDULER_READY, false);
            }
            {
                let obj40 = world.objects.get_mut(&40).unwrap();
                obj40.registry_word = Some(0);
                obj40.set_countdown(-1);
                obj40.set_flags(SCHEDULER_READY, true);
                obj40.stack.push(Frame {
                    tree: 4104,
                    node: 0,
                    stack_object: 40,
                    parameters: [5].into(),
                    locals: Default::default(),
                    primitive_state: 0,
                    code_owner_type: 4,
                });
            }
            world.dialogs.records.push(Dialog {
                caller: 40,
                operands: [0, 0, 0, 0, 0, 1, 0, 0],
                status: 0,
            });
            let mut lot =
                synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
            lot.special_panels.call_neighbor = -1;
            let session = two_player_session(Some(10), Some(20));
            lot.attach_coop_context(
                CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
            )
            .expect("attach");
            (lot, session)
        };
        let (mut dp_host, mut dp_session) = build_dialog_then_panel_lot();
        let (mut dp_peer, _) = build_dialog_then_panel_lot();
        let dp_b1 = TickBatch {
            epoch: dp_session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let dp_a1 = dp_session.apply_batch(&dp_b1).expect("dp tick 1");
        let dp_r1 = dp_host
            .apply_coop_batch(&dp_a1, &mut dp_session)
            .expect("dp step 1");
        let (dp_dlg, dp_shown) = dp_r1
            .opened_dialog
            .expect("ordinary dialog opens first in end-of-update");
        assert!(dp_host.has_active_emergency());
        let dp_b2 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: dp_session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(2),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: dp_dlg,
                    answer: DialogAnswer {
                        status: dp_shown.answers[0],
                        bitmap_id: None,
                        text: None,
                    },
                },
            }],
        };
        let dp_a2 = dp_session.apply_batch(&dp_b2).expect("dp tick 2");
        let dp_r2 = dp_host
            .apply_coop_batch(&dp_a2, &mut dp_session)
            .expect("dp step 2");
        let (dp_sp_id, _) = dp_r2
            .opened_special_panel
            .expect("CallNeighbor special panel opens after ordinary dialog");
        assert!(dp_host.has_active_emergency());
        let dp_b3 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: dp_session.epoch,
            tick: Tick(3),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![
                StampedCommand {
                    tick: Tick(3),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: Command::SetPaused { paused: true },
                },
                StampedCommand {
                    tick: Tick(3),
                    sequence: 1,
                    issuer: PlayerId(1),
                    command: Command::AnswerBlockingDialog {
                        dialog_id: dp_sp_id,
                        answer: special_panel_response_to_dialog_answer(
                            &crate::SpecialPanelResponse::Neighbor(None),
                        ),
                    },
                },
            ],
        };
        let dp_a3 = dp_session.apply_batch(&dp_b3).expect("dp tick 3");
        let dp_r3 = dp_host
            .apply_coop_batch(&dp_a3, &mut dp_session)
            .expect("dp step 3");
        assert!(!dp_r3.stepped);
        assert!(dp_host.has_active_emergency());
        let dp_snap = dp_host.coop_snapshot_bytes().expect("dp snap");
        let dp_fp = dp_host.coop_state_fingerprint(&dp_session);
        dp_peer
            .restore_coop_snapshot_verified(&dp_snap, dp_session.clone(), dp_fp)
            .expect("dp verified restore");
        assert!(
            dp_peer.has_active_emergency(),
            "ordinary dialog + CallNeighbor special panel restore must preserve emergency lock"
        );

        // Case 6 (Round 7): single-player `Lot::restore` on a play-mode save
        // that skipped a tick-0 frame error (person definition word 101 bit 1)
        // before reaching `GSC 10` + blocking dialog. Restoring must probe in
        // play mode so it skips the same tick-0 frame error and reconstructs
        // `has_active_emergency() == true`.
        let build_play_mode_frame_error_lot = || {
            let (mut program, catalog, mut world) = run_expr_world();
            program.labels_hold_no_token = true;
            let lib_data = program.libraries.get_mut(&0).unwrap();
            lib_data.behaviors.insert(
                4103,
                Behavior {
                    format: 0x8002,
                    kind: 0,
                    args: 0,
                    locals: 0,
                    revision: 0,
                    instructions: vec![
                        // 0: GSC 10 (register fire on self)
                        Instruction {
                            opcode: 1,
                            on_true: 1,
                            on_false: 1,
                            operands: [10, 0, 0, 0, 0, 0, 0, 0],
                        },
                        // 1: Ordinary blocking Yes/No dialog
                        Instruction {
                            opcode: 36,
                            on_true: 2,
                            on_false: 2,
                            operands: [0, 0, 0, 0, 0, 1, 0, 0],
                        },
                        // 2: GSC 11 (unregister fire on self)
                        Instruction {
                            opcode: 1,
                            on_true: 3,
                            on_false: 3,
                            operands: [11, 0, 0, 0, 0, 0, 0, 0],
                        },
                        // 3: Sleep
                        Instruction {
                            opcode: 0,
                            on_true: 3,
                            on_false: 3,
                            operands: [0; 8],
                        },
                    ],
                },
            );
            for chunk in 1..=4 {
                let mut words = [0i16; crate::DEFINITION_WORDS];
                if chunk == 1 {
                    // Definition word 101 bit 1 triggers a tick-0 frame error
                    // in strict mode that `step_play` skips.
                    words[101] = 2;
                }
                lib_data.definitions.insert(chunk, words);
            }
            for obj in world.objects.values_mut() {
                obj.registry_word = Some(0);
                obj.set_flags(SCHEDULER_READY, false);
            }
            {
                let obj40 = world.objects.get_mut(&40).unwrap();
                obj40.registry_word = Some(0);
                obj40.set_countdown(-1);
                obj40.set_flags(SCHEDULER_READY, true);
                obj40.stack.push(Frame {
                    tree: 4103,
                    node: 0,
                    stack_object: 40,
                    parameters: [5].into(),
                    locals: Default::default(),
                    primitive_state: 0,
                    code_owner_type: 4,
                });
            }
            let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("0").unwrap());
            lot.wait_for_answers();
            lot
        };
        let mut play_lot = build_play_mode_frame_error_lot();
        assert_eq!(
            play_lot.step_play().unwrap_err(),
            crate::boot::StepError::Asking { tick: 1 }
        );
        assert!(play_lot.world().fires.is_empty());
        assert!(play_lot.has_active_emergency());
        let play_answer = play_lot.asking().unwrap().shown.answers[0];
        play_lot
            .answer(play_answer)
            .expect("answer play-mode dialog");
        assert!(play_lot.has_active_emergency());
        let saved_play = play_lot.save().expect("save play-mode lot");
        let mut restored_play = build_play_mode_frame_error_lot();
        restored_play
            .restore(saved_play)
            .expect("restore play-mode save");
        assert!(restored_play.world().fires.is_empty());
        assert!(
            restored_play.has_active_emergency(),
            "single-player restore must reconstruct emergency lock for play-mode saves that skipped a tick-0 frame error"
        );

        // Case 7 (Round 8): multi-prompt tick where an earlier prompt had fire
        // active (`GSC 10 -> inline special panel -> GSC 11 -> ordinary dialog`).
        // Both (7a) single-player save with a pre-queued later response and
        // (7b) co-op paused snapshot after answering both prompts must keep
        // `has_active_emergency() == true` across restore and stay in lockstep
        // until replay clears the fire.
        let build_fire_clear_between_prompts_lot = || {
            let (mut program, catalog, mut world) = run_expr_world();
            program.labels_hold_no_token = true;
            let lib_data = program.libraries.get_mut(&0).unwrap();
            lib_data.behaviors.insert(
                4105,
                Behavior {
                    format: 0x8002,
                    kind: 0,
                    args: 1,
                    locals: 0,
                    revision: 0,
                    instructions: vec![
                        // 0: GSC 10 (register fire on self)
                        Instruction {
                            opcode: 1,
                            on_true: 1,
                            on_false: 1,
                            operands: [10, 0, 0, 0, 0, 0, 0, 0],
                        },
                        // 1: Inline special panel (fire IS active here)
                        Instruction {
                            opcode: 36,
                            on_true: 2,
                            on_false: 2,
                            operands: [0, 0, 0, 0, 0, 12, 0, 0],
                        },
                        // 2: GSC 11 (unregister fire on self)
                        Instruction {
                            opcode: 1,
                            on_true: 3,
                            on_false: 3,
                            operands: [11, 0, 0, 0, 0, 0, 0, 0],
                        },
                        // 3: Sleep
                        Instruction {
                            opcode: 0,
                            on_true: 3,
                            on_false: 3,
                            operands: [0; 8],
                        },
                    ],
                },
            );
            for chunk in 1..=4 {
                lib_data
                    .definitions
                    .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
            }
            for obj in world.objects.values_mut() {
                obj.registry_word = Some(0);
                obj.set_flags(SCHEDULER_READY, false);
            }
            {
                let obj40 = world.objects.get_mut(&40).unwrap();
                obj40.registry_word = Some(0);
                obj40.set_countdown(-1);
                obj40.set_flags(SCHEDULER_READY, true);
                obj40.stack.push(Frame {
                    tree: 4105,
                    node: 0,
                    stack_object: 40,
                    parameters: [5].into(),
                    locals: Default::default(),
                    primitive_state: 0,
                    code_owner_type: 4,
                });
            }
            world.dialogs.records.push(Dialog {
                caller: 40,
                operands: [0, 0, 0, 0, 0, 1, 0, 0],
                status: 0,
            });
            let mut lot =
                synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
            let session = two_player_session(Some(10), Some(20));
            lot.attach_coop_context(
                CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
            )
            .expect("attach");
            (lot, session)
        };
        let (mut fc_host, mut fc_session) = build_fire_clear_between_prompts_lot();
        let (mut fc_peer, _) = build_fire_clear_between_prompts_lot();
        let fc_b1 = TickBatch {
            epoch: fc_session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let fc_a1 = fc_session.apply_batch(&fc_b1).expect("fc tick 1");
        let fc_r1 = fc_host
            .apply_coop_batch(&fc_a1, &mut fc_session)
            .expect("fc step 1");
        let (fc_sp_id, _) = fc_r1
            .opened_special_panel
            .expect("inline special panel opens while fire is active");
        assert!(fc_host.has_active_emergency());
        let fc_b2 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: fc_session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(2),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: fc_sp_id,
                    answer: special_panel_response_to_dialog_answer(
                        &crate::SpecialPanelResponse::Dismissed,
                    ),
                },
            }],
        };
        let fc_a2 = fc_session.apply_batch(&fc_b2).expect("fc tick 2");
        let fc_r2 = fc_host
            .apply_coop_batch(&fc_a2, &mut fc_session)
            .expect("fc step 2");
        let (fc_dlg_id, fc_dlg_shown) = fc_r2
            .opened_dialog
            .expect("ordinary dialog opens after GSC 11 clears fire");
        let fc_b3 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: fc_session.epoch,
            tick: Tick(3),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![
                StampedCommand {
                    tick: Tick(3),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: Command::SetPaused { paused: true },
                },
                StampedCommand {
                    tick: Tick(3),
                    sequence: 1,
                    issuer: PlayerId(1),
                    command: Command::AnswerBlockingDialog {
                        dialog_id: fc_dlg_id,
                        answer: DialogAnswer {
                            status: fc_dlg_shown.answers[0],
                            bitmap_id: None,
                            text: None,
                        },
                    },
                },
            ],
        };
        let fc_a3 = fc_session.apply_batch(&fc_b3).expect("fc tick 3");
        let fc_r3 = fc_host
            .apply_coop_batch(&fc_a3, &mut fc_session)
            .expect("fc step 3");
        assert!(!fc_r3.stepped);
        assert!(
            fc_host.has_active_emergency(),
            "host preserves emergency lock across multi-prompt tick until replay finishes"
        );
        let fc_snap = fc_host.coop_snapshot_bytes().expect("fc snap");
        let fc_fp = fc_host.coop_state_fingerprint(&fc_session);
        let mut fc_peer_session = fc_session.clone();
        fc_peer
            .restore_coop_snapshot_verified(&fc_snap, fc_peer_session.clone(), fc_fp)
            .expect("fc verified restore");
        assert!(
            fc_peer.has_active_emergency(),
            "restored peer must match host emergency lock across multi-prompt tick before replay"
        );
        let fc_b4 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: fc_session.epoch,
            tick: Tick(4),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(4),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetMode {
                    mode: PlayerMode::Build,
                },
            }],
        };
        let fc_a4_h = fc_session.apply_batch(&fc_b4).expect("fc tick 4 h");
        let fc_a4_p = fc_peer_session.apply_batch(&fc_b4).expect("fc tick 4 p");
        let fc_r4_h = fc_host
            .apply_coop_batch(&fc_a4_h, &mut fc_session)
            .expect("fc step 4 h");
        let fc_r4_p = fc_peer
            .apply_coop_batch(&fc_a4_p, &mut fc_peer_session)
            .expect("fc step 4 p");
        assert!(matches!(
            fc_r4_h.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert!(matches!(
            fc_r4_p.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert_eq!(
            fc_host.coop_state_fingerprint(&fc_session),
            fc_peer.coop_state_fingerprint(&fc_peer_session)
        );

        // Case 7b (Round 8): single-player lot with a pre-queued response for
        // a later CallNeighbor special panel (`queue_special_panel_responses`),
        // where `GSC 10` registers a fire and opens an ordinary blocking dialog
        // before the later panel. Saving immediately after answering the
        // ordinary dialog and restoring must still reconstruct the emergency
        // lock even though `special_panel_responses` is non-empty.
        let (mut preq_lot, _) = build_dialog_then_panel_lot();
        preq_lot.coop = None;
        preq_lot.wait_for_answers();
        preq_lot
            .queue_special_panel_responses(&[crate::SpecialPanelResponse::Neighbor(None)])
            .expect("pre-queue later special panel response");
        assert_eq!(
            preq_lot.step().unwrap_err(),
            crate::boot::StepError::Asking { tick: 1 }
        );
        assert!(preq_lot.has_active_emergency());
        let preq_ans = preq_lot.asking().unwrap().shown.answers[0];
        preq_lot.answer(preq_ans).expect("answer ordinary dialog");
        assert!(preq_lot.has_active_emergency());
        let preq_saved = preq_lot.save().expect("save preq lot");
        let (mut preq_restored, _) = build_dialog_then_panel_lot();
        preq_restored.coop = None;
        preq_restored
            .restore(preq_saved)
            .expect("restore preq saved lot");
        assert!(
            preq_restored.has_active_emergency(),
            "restoring with a pre-queued later special panel response must still preserve the ordinary-dialog emergency lock"
        );

        // Case 8a (Round 9): co-op snapshot taken BETWEEN prompts in a
        // multi-prompt tick (`GSC 10 -> special panel (answered) -> GSC 11 ->
        // ordinary dialog OPEN`). Restoring mid-tick must reconstruct the
        // earlier prompt's `answered_emergency = true` alongside the open
        // dialog so answering that dialog under pause keeps host and peer in
        // lockstep (both `Refused(_)` on `SetMode(Build)`).
        let (mut mid_host, mut mid_session) = build_fire_clear_between_prompts_lot();
        let (mut mid_peer, _) = build_fire_clear_between_prompts_lot();
        let mid_b1 = TickBatch {
            epoch: mid_session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let mid_a1 = mid_session.apply_batch(&mid_b1).expect("mid tick 1");
        let mid_r1 = mid_host
            .apply_coop_batch(&mid_a1, &mut mid_session)
            .expect("mid step 1");
        let (mid_sp_id, _) = mid_r1
            .opened_special_panel
            .expect("special panel opens while fire is active");
        let mid_b2 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: mid_session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(2),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::AnswerBlockingDialog {
                    dialog_id: mid_sp_id,
                    answer: special_panel_response_to_dialog_answer(
                        &crate::SpecialPanelResponse::Dismissed,
                    ),
                },
            }],
        };
        let mid_a2 = mid_session.apply_batch(&mid_b2).expect("mid tick 2");
        let mid_r2 = mid_host
            .apply_coop_batch(&mid_a2, &mut mid_session)
            .expect("mid step 2");
        let (mid_dlg_id, mid_dlg_shown) = mid_r2
            .opened_dialog
            .expect("ordinary dialog opens after GSC 11");
        // Snapshot taken while the ordinary dialog is STILL OPEN.
        let mid_snap = mid_host.coop_snapshot_bytes().expect("mid snap");
        let mid_fp = mid_host.coop_state_fingerprint(&mid_session);
        let mut mid_peer_session = mid_session.clone();
        mid_peer
            .restore_coop_snapshot_verified(&mid_snap, mid_peer_session.clone(), mid_fp)
            .expect("mid verified restore");
        let mid_b3 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: mid_session.epoch,
            tick: Tick(3),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![
                StampedCommand {
                    tick: Tick(3),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: Command::SetPaused { paused: true },
                },
                StampedCommand {
                    tick: Tick(3),
                    sequence: 1,
                    issuer: PlayerId(1),
                    command: Command::AnswerBlockingDialog {
                        dialog_id: mid_dlg_id,
                        answer: DialogAnswer {
                            status: mid_dlg_shown.answers[0],
                            bitmap_id: None,
                            text: None,
                        },
                    },
                },
            ],
        };
        let mid_a3_h = mid_session.apply_batch(&mid_b3).expect("mid tick 3 h");
        let mid_a3_p = mid_peer_session.apply_batch(&mid_b3).expect("mid tick 3 p");
        let _ = mid_host
            .apply_coop_batch(&mid_a3_h, &mut mid_session)
            .expect("mid step 3 h");
        let _ = mid_peer
            .apply_coop_batch(&mid_a3_p, &mut mid_peer_session)
            .expect("mid step 3 p");
        assert!(mid_host.has_active_emergency());
        assert!(
            mid_peer.has_active_emergency(),
            "peer restored between prompts must retain earlier prompt emergency once open dialog is answered under pause"
        );
        let mid_b4 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: mid_session.epoch,
            tick: Tick(4),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(4),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetMode {
                    mode: PlayerMode::Build,
                },
            }],
        };
        let mid_a4_h = mid_session.apply_batch(&mid_b4).expect("mid tick 4 h");
        let mid_a4_p = mid_peer_session.apply_batch(&mid_b4).expect("mid tick 4 p");
        let mid_r4_h = mid_host
            .apply_coop_batch(&mid_a4_h, &mut mid_session)
            .expect("mid step 4 h");
        let mid_r4_p = mid_peer
            .apply_coop_batch(&mid_a4_p, &mut mid_peer_session)
            .expect("mid step 4 p");
        assert!(matches!(
            mid_r4_h.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert!(matches!(
            mid_r4_p.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert_eq!(
            mid_host.coop_state_fingerprint(&mid_session),
            mid_peer.coop_state_fingerprint(&mid_peer_session)
        );

        // Case 8b (Round 9): answering a fire-free first prompt while paused
        // when a fire + second prompt occur LATER in the same tick
        // (`special panel (no fire) -> GSC 10 -> ordinary dialog`). Restore must
        // NOT probe ahead into the unreached second prompt that no saved answer
        // covers, so both host and restored peer keep `has_active_emergency() == false`.
        let (mut fut_host, mut fut_session) = build_mixed_panel_then_dialog_lot();
        let (mut fut_peer, _) = build_mixed_panel_then_dialog_lot();
        let fut_b1 = TickBatch {
            epoch: fut_session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let fut_a1 = fut_session.apply_batch(&fut_b1).expect("fut tick 1");
        let fut_r1 = fut_host
            .apply_coop_batch(&fut_a1, &mut fut_session)
            .expect("fut step 1");
        let (fut_sp_id, _) = fut_r1
            .opened_special_panel
            .expect("fire-free special panel opens first");
        assert!(!fut_host.has_active_emergency());
        let fut_b2 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: fut_session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![
                StampedCommand {
                    tick: Tick(2),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: Command::SetPaused { paused: true },
                },
                StampedCommand {
                    tick: Tick(2),
                    sequence: 1,
                    issuer: PlayerId(1),
                    command: Command::AnswerBlockingDialog {
                        dialog_id: fut_sp_id,
                        answer: special_panel_response_to_dialog_answer(
                            &crate::SpecialPanelResponse::Dismissed,
                        ),
                    },
                },
            ],
        };
        let fut_a2 = fut_session.apply_batch(&fut_b2).expect("fut tick 2");
        let fut_r2 = fut_host
            .apply_coop_batch(&fut_a2, &mut fut_session)
            .expect("fut step 2");
        assert!(!fut_r2.stepped);
        assert!(!fut_host.has_active_emergency());
        let fut_snap = fut_host.coop_snapshot_bytes().expect("fut snap");
        let fut_fp = fut_host.coop_state_fingerprint(&fut_session);
        let fut_peer_session = fut_session.clone();
        fut_peer
            .restore_coop_snapshot_verified(&fut_snap, fut_peer_session.clone(), fut_fp)
            .expect("fut verified restore");
        assert!(
            !fut_peer.has_active_emergency(),
            "restored peer must not acquire an emergency from an unreached future prompt"
        );
        assert_eq!(
            fut_host.coop_state_fingerprint(&fut_session),
            fut_peer.coop_state_fingerprint(&fut_peer_session)
        );

        // Case 9 (Round 10 & 11): Case 8b with a pre-queued valid answer for
        // the second, ordinary dialog AND fire registration gated on Global 3
        // returning the peer-selected Sim (`20`, via `activity_owners[40] = PlayerId(2)`).
        // Answering special panel inside `apply_coop_batch` while paused must run
        // the live probe WITH `CoopVmContext` attached (not single-player
        // semantics where Global 3 is host Sim `10`), so BOTH live host and
        // restored peer register the fire (`has_active_emergency() == true`)
        // and BOTH return `Refused(_)` on `SetMode(Build)`.
        let build_global3_gated_fire_lot = || {
            let (mut program, catalog, mut world) = run_expr_world();
            program.labels_hold_no_token = true;
            let lib_data = program.libraries.get_mut(&0).unwrap();
            lib_data.behaviors.insert(
                4106,
                Behavior {
                    format: 0x8002,
                    kind: 0,
                    args: 1,
                    locals: 0,
                    revision: 0,
                    instructions: vec![
                        // 0: Inline special panel (before fire)
                        Instruction {
                            opcode: 36,
                            on_true: 1,
                            on_false: 1,
                            operands: [0, 0, 0, 0, 0, 12, 0, 0],
                        },
                        // 1: Expression `Global[3] == Literal(20)` — true on
                        //    object 40 (owned by PlayerId(2)) ONLY when
                        //    `CoopVmContext` is attached.
                        Instruction {
                            opcode: 2,
                            on_true: 2,
                            on_false: 3,
                            operands: [3, 0, 20, 0, 0, 2, 6, 7],
                        },
                        // 2: GSC 10 (register fire on self)
                        Instruction {
                            opcode: 1,
                            on_true: 3,
                            on_false: 3,
                            operands: [10, 0, 0, 0, 0, 0, 0, 0],
                        },
                        // 3: Sleep
                        Instruction {
                            opcode: 0,
                            on_true: 3,
                            on_false: 3,
                            operands: [0; 8],
                        },
                    ],
                },
            );
            for chunk in 1..=4 {
                lib_data
                    .definitions
                    .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
            }
            for obj in world.objects.values_mut() {
                obj.registry_word = Some(0);
                obj.set_flags(SCHEDULER_READY, false);
            }
            {
                let obj40 = world.objects.get_mut(&40).unwrap();
                obj40.registry_word = Some(0);
                obj40.set_countdown(-1);
                obj40.set_flags(SCHEDULER_READY, true);
                obj40.stack.push(Frame {
                    tree: 4106,
                    node: 0,
                    stack_object: 40,
                    parameters: [5].into(),
                    locals: Default::default(),
                    primitive_state: 0,
                    code_owner_type: 4,
                });
            }
            world.dialogs.records.push(Dialog {
                caller: 40,
                operands: [0, 0, 0, 0, 0, 1, 0, 0],
                status: 0,
            });
            let mut lot =
                synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
            let session = two_player_session(Some(10), Some(20));
            let mut ctx =
                CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap());
            ctx.record_activity_owner(40, PlayerId(2));
            lot.attach_coop_context(ctx).expect("attach");
            (lot, session)
        };
        let (mut pq_host, mut pq_session) = build_global3_gated_fire_lot();
        let (mut pq_peer, _) = build_global3_gated_fire_lot();
        pq_host.player = crate::tick::Answers::choices(&[2]);
        let pq_b1 = TickBatch {
            epoch: pq_session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            commands: Vec::new(),
        };
        let pq_a1 = pq_session.apply_batch(&pq_b1).expect("pq tick 1");
        let pq_r1 = pq_host
            .apply_coop_batch(&pq_a1, &mut pq_session)
            .expect("pq step 1");
        let (pq_sp_id, _) = pq_r1
            .opened_special_panel
            .expect("special panel opens first before pre-queued ordinary dialog");
        let pq_b2 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: pq_session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![
                StampedCommand {
                    tick: Tick(2),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: Command::SetPaused { paused: true },
                },
                StampedCommand {
                    tick: Tick(2),
                    sequence: 1,
                    issuer: PlayerId(1),
                    command: Command::AnswerBlockingDialog {
                        dialog_id: pq_sp_id,
                        answer: special_panel_response_to_dialog_answer(
                            &crate::SpecialPanelResponse::Dismissed,
                        ),
                    },
                },
            ],
        };
        let pq_a2 = pq_session.apply_batch(&pq_b2).expect("pq tick 2");
        let _ = pq_host
            .apply_coop_batch(&pq_a2, &mut pq_session)
            .expect("pq step 2");
        let pq_snap = pq_host.coop_snapshot_bytes().expect("pq snap");
        let pq_fp = pq_host.coop_state_fingerprint(&pq_session);
        let mut pq_peer_session = pq_session.clone();
        pq_peer
            .restore_coop_snapshot_verified(&pq_snap, pq_peer_session.clone(), pq_fp)
            .expect("pq verified restore");
        assert!(
            pq_host.has_active_emergency(),
            "live host probe must run with CoopVmContext so Global 3 matches peer Sim 20"
        );
        assert!(
            pq_peer.has_active_emergency(),
            "restored peer probe must match live host emergency lock"
        );
        let pq_b3 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: pq_session.epoch,
            tick: Tick(3),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(3),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::SetMode {
                    mode: PlayerMode::Build,
                },
            }],
        };
        let pq_a3_h = pq_session.apply_batch(&pq_b3).expect("pq tick 3 h");
        let pq_a3_p = pq_peer_session.apply_batch(&pq_b3).expect("pq tick 3 p");
        let pq_r3_h = pq_host
            .apply_coop_batch(&pq_a3_h, &mut pq_session)
            .expect("pq step 3 h");
        let pq_r3_p = pq_peer
            .apply_coop_batch(&pq_a3_p, &mut pq_peer_session)
            .expect("pq step 3 p");
        assert!(matches!(
            pq_r3_h.command_results[0].1,
            CoopCommandStatus::Refused(_)
        ));
        assert_eq!(
            pq_r3_h.command_results[0].1, pq_r3_p.command_results[0].1,
            "host and restored peer must return identical Refused status on SetMode(Build)"
        );
        assert_eq!(
            pq_host.coop_state_fingerprint(&pq_session),
            pq_peer.coop_state_fingerprint(&pq_peer_session)
        );
    }

    #[test]
    fn coop_trigger_event_owner_icon_is_lockstep_deterministic() {
        let informing_operands = [0, 0, 0, 0, 0, 0, 0, 0x81]; // non-modal (0x80) + informs (0x01), kind 0
        let show_info = Behavior {
            format: 0x8002,
            kind: 0,
            args: 0,
            locals: 0,
            revision: 0,
            instructions: vec![
                Instruction {
                    opcode: 2, // My Attribute[0] := 77
                    on_true: 1,
                    on_false: 0xff,
                    operands: [0, 0, 77, 0, 0, 5, 0, 7],
                },
                Instruction {
                    opcode: 36, // Dialog (informs + non-modal)
                    on_true: 0xfe,
                    on_false: 0xff,
                    operands: informing_operands,
                },
            ],
        };

        let make_lot = || {
            let (mut program, catalog, mut world) = run_expr_world();
            program.labels_hold_no_token = true;
            let lib_data = program.libraries.get_mut(&0).unwrap();
            lib_data.behaviors.insert(4100, show_info.clone());
            lib_data
                .names
                .insert(4100, "show situation info".to_owned());
            for chunk in 1..=4 {
                lib_data
                    .definitions
                    .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
            }
            world.globals[19] = 2; // Live
            for obj in world.objects.values_mut() {
                obj.registry_word = Some(0);
                obj.set_flags(SCHEDULER_READY, false);
            }
            world.objects.get_mut(&40).unwrap().attributes = vec![0; 4];
            world.event_owner = 40;
            synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap())
        };

        let mut host = make_lot();
        let mut peer = make_lot();
        let mut host_session = two_player_session(Some(10), Some(20));
        host_session.time.explicit_pause = true;
        let mut peer_session = host_session.clone();
        host.attach_coop_context(
            CoopVmContext::new(host_session.clone())
                .with_frames(Frames::parse("none").unwrap())
                .with_play_mode(true),
        )
        .expect("host attach");
        peer.attach_coop_context(
            CoopVmContext::new(peer_session.clone())
                .with_frames(Frames::parse("none").unwrap())
                .with_play_mode(true),
        )
        .expect("peer attach");

        let batch = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: host_session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(1),
                sequence: 0,
                issuer: PlayerId(2),
                command: Command::TriggerEventOwnerIcon,
            }],
        };
        let a_host = host_session.apply_batch(&batch).expect("host batch");
        let a_peer = peer_session.apply_batch(&batch).expect("peer batch");
        let r_host = host
            .apply_coop_batch(&a_host, &mut host_session)
            .expect("host apply");
        let r_peer = peer
            .apply_coop_batch(&a_peer, &mut peer_session)
            .expect("peer apply");

        assert_eq!(r_host.command_results[0].1, CoopCommandStatus::Applied);
        assert_eq!(r_peer.command_results[0].1, CoopCommandStatus::Applied);
        assert_eq!(r_host.command_non_modal_shown, vec![40]);
        assert_eq!(r_peer.command_non_modal_shown, vec![40]);
        assert_eq!(host.world.objects[&40].attributes[0], 77);
        assert_eq!(peer.world.objects[&40].attributes[0], 77);
        assert_eq!(r_host.world_hash, r_peer.world_hash);
        assert_eq!(r_host.state_fingerprint, r_peer.state_fingerprint);

        // Even while paused, the informing non-modal dialog promoted by the
        // callback must receive a deterministic prompt ID and accept an answer.
        let prompt_h = host
            .coop_non_modal_prompt(40, informing_operands)
            .expect("host prompt ID for informing callback dialog");
        let prompt_p = peer
            .coop_non_modal_prompt(40, informing_operands)
            .expect("peer prompt ID for informing callback dialog");
        assert_eq!(prompt_h, prompt_p);
        let batch2 = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: host_session.epoch,
            tick: Tick(2),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![StampedCommand {
                tick: Tick(2),
                sequence: 0,
                issuer: PlayerId(1),
                command: Command::AnswerNonModalPrompt {
                    prompt: prompt_h,
                    caller: 40,
                    operands: informing_operands,
                    answer: DialogAnswer {
                        status: 2,
                        bitmap_id: None,
                        text: None,
                    },
                },
            }],
        };
        let a2_h = host_session.apply_batch(&batch2).expect("host batch 2");
        let a2_p = peer_session.apply_batch(&batch2).expect("peer batch 2");
        let r2_h = host
            .apply_coop_batch(&a2_h, &mut host_session)
            .expect("host apply 2");
        let r2_p = peer
            .apply_coop_batch(&a2_p, &mut peer_session)
            .expect("peer apply 2");
        assert_eq!(r2_h.command_results[0].1, CoopCommandStatus::Applied);
        assert_eq!(r2_p.command_results[0].1, CoopCommandStatus::Applied);
        assert!(host.non_modal_dialogs().is_empty());
        assert!(peer.non_modal_dialogs().is_empty());
        assert_eq!(r2_h.world_hash, r2_p.world_hash);
        assert_eq!(r2_h.state_fingerprint, r2_p.state_fingerprint);
    }

    #[test]
    fn reconcile_coop_failover_preserves_snapshot_fingerprint_and_activity_owners_parity() {
        let make_lot = || {
            let (mut program, catalog, mut world) = run_expr_world();
            let lib_data = program.libraries.get_mut(&0).unwrap();
            for chunk in 1..=4 {
                lib_data
                    .definitions
                    .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
            }
            world.globals[19] = 2; // Live
            for obj in world.objects.values_mut() {
                obj.registry_word = Some(0);
                obj.set_flags(SCHEDULER_READY, false);
            }
            synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap())
        };

        // 3 players: P1 (Host, rotation 0), P2 (Peer, rotation 2), P3 (Peer, rotation 1).
        let mut session_p2 = two_player_session(Some(10), Some(20));
        session_p2.players.insert(
            PlayerId(3),
            sims_net::PerPlayerState {
                player_id: PlayerId(3),
                name: "P3".into(),
                role: sims_net::PlayerRole::Peer,
                mode: PlayerMode::Live,
                selected_sim: None,
                camera_rotation: sims_net::CameraRotation::new(1),
                endpoint_hint: None,
                transport_addr: None,
            },
        );
        session_p2
            .players
            .get_mut(&PlayerId(1))
            .unwrap()
            .camera_rotation = sims_net::CameraRotation::new(0);
        session_p2
            .players
            .get_mut(&PlayerId(2))
            .unwrap()
            .camera_rotation = sims_net::CameraRotation::new(2);

        let mut p2_lot = make_lot();
        let mut p3_lot = make_lot();

        let mut p2_ctx = CoopVmContext::new(session_p2.clone())
            .with_frames(Frames::parse("none").unwrap())
            .with_play_mode(true);
        // Departed host P1 owns an active Sim interaction, while P2 owns another.
        p2_ctx.activity_owners.insert(10, PlayerId(1));
        p2_ctx.activity_owners.insert(20, PlayerId(2));
        p2_lot
            .attach_coop_context(p2_ctx.clone())
            .expect("p2 attach");
        p3_lot.attach_coop_context(p2_ctx).expect("p3 attach");

        // P1 crashes; P2 promotes to Host in `session_p2` (epoch 2, host_id = P2, P1 removed).
        session_p2.promote_host(PlayerId(2)).expect("promote P2");
        assert_eq!(session_p2.epoch, sims_net::Epoch(2));
        assert_eq!(session_p2.host_id, PlayerId(2));

        // Immediately reconcile P2's Lot BEFORE capturing the failover snapshot!
        p2_lot.reconcile_coop_failover(&session_p2);
        assert_eq!(p2_lot.view_rotation(), 2);
        assert_eq!(
            p2_lot.coop().unwrap().activity_owners.get(&10),
            None,
            "departed host P1 must be pruned from activity_owners before snapshot capture"
        );
        assert_eq!(
            p2_lot.coop().unwrap().activity_owners.get(&20),
            Some(&PlayerId(2))
        );

        // Capture failover snapshot on P2 and restore with strict fingerprint verification on P3.
        let snap = p2_lot
            .coop_snapshot_bytes()
            .expect("failover snapshot bytes");
        let expected_fp = p2_lot.coop_state_fingerprint(&session_p2);
        let mut session_p3 = session_p2.clone();
        p3_lot
            .restore_coop_snapshot_verified(&snap, session_p3.clone(), expected_fp)
            .expect("P3 failover snapshot verification must succeed with different host/peer camera rotations");

        // Step next epoch-2 tick on both P2 and P3: hashes must remain bit-exact!
        let next_batch = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: session_p2.epoch,
            tick: session_p2.current_tick.next(),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: Vec::new(),
        };
        let a2 = session_p2.apply_batch(&next_batch).expect("p2 apply");
        let a3 = session_p3.apply_batch(&next_batch).expect("p3 apply");
        let r2 = p2_lot
            .apply_coop_batch(&a2, &mut session_p2)
            .expect("p2 step");
        let r3 = p3_lot
            .apply_coop_batch(&a3, &mut session_p3)
            .expect("p3 step");
        assert_eq!(r2.world_hash, r3.world_hash);
        assert_eq!(r2.state_fingerprint, r3.state_fingerprint);
    }

    #[test]
    fn out_of_bounds_buy_build_edits_are_refused_deterministically() {
        let make_lot = || {
            let (mut program, catalog, mut world) = run_expr_world();
            let lib_data = program.libraries.get_mut(&0).unwrap();
            for chunk in 1..=4 {
                lib_data
                    .definitions
                    .insert(chunk, [0i16; crate::DEFINITION_WORDS]);
            }
            world.globals[19] = 2; // Live
            for obj in world.objects.values_mut() {
                obj.registry_word = Some(0);
                obj.set_flags(SCHEDULER_READY, false);
            }
            synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap())
        };

        let mut host = make_lot();
        let mut peer = make_lot();
        let mut host_session = two_player_session(Some(10), Some(20));
        host_session.players.get_mut(&PlayerId(1)).unwrap().mode = PlayerMode::Buy;
        host_session.players.get_mut(&PlayerId(2)).unwrap().mode = PlayerMode::Build;
        let mut peer_session = host_session.clone();
        host.attach_coop_context(
            CoopVmContext::new(host_session.clone())
                .with_frames(Frames::parse("none").unwrap())
                .with_play_mode(true),
        )
        .expect("host attach");
        peer.attach_coop_context(
            CoopVmContext::new(peer_session.clone())
                .with_frames(Frames::parse("none").unwrap())
                .with_play_mode(true),
        )
        .expect("peer attach");

        let batch = TickBatch {
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
            epoch: host_session.epoch,
            tick: Tick(1),
            pacing_hint_ms: 0,
            host_fingerprint: None,
            commands: vec![
                StampedCommand {
                    tick: Tick(1),
                    sequence: 0,
                    issuer: PlayerId(1),
                    command: Command::BuyBuild(BuyBuildEdit::BuyObject {
                        guid: 0x2001,
                        position: [-128, 320, 1],
                        facing: 0,
                        container: None,
                    }),
                },
                StampedCommand {
                    tick: Tick(1),
                    sequence: 1,
                    issuer: PlayerId(1),
                    command: Command::BuyBuild(BuyBuildEdit::MoveObject {
                        object_id: 40,
                        position: [320, 320, 3],
                        facing: 0,
                        container: None,
                    }),
                },
                StampedCommand {
                    tick: Tick(1),
                    sequence: 2,
                    issuer: PlayerId(2),
                    command: Command::BuyBuild(BuyBuildEdit::PlaceWall {
                        x: -1,
                        y: 5,
                        level: 1,
                        style: 1,
                        pattern: 0,
                    }),
                },
                StampedCommand {
                    tick: Tick(1),
                    sequence: 3,
                    issuer: PlayerId(2),
                    command: Command::BuyBuild(BuyBuildEdit::SetFloorTile {
                        x: 5,
                        y: 5,
                        level: 0,
                        pattern: 1,
                    }),
                },
                StampedCommand {
                    tick: Tick(1),
                    sequence: 4,
                    issuer: PlayerId(2),
                    command: Command::BuyBuild(BuyBuildEdit::SetTerrainHeight {
                        x: 500,
                        y: 500,
                        height: 10,
                    }),
                },
            ],
        };
        let a_h = host_session.apply_batch(&batch).expect("host batch");
        let a_p = peer_session.apply_batch(&batch).expect("peer batch");
        let r_h = host
            .apply_coop_batch(&a_h, &mut host_session)
            .expect("host step");
        let r_p = peer
            .apply_coop_batch(&a_p, &mut peer_session)
            .expect("peer step");

        assert_eq!(r_h.command_results.len(), 5);
        for (i, (_, status)) in r_h.command_results.iter().enumerate() {
            assert!(
                matches!(status, CoopCommandStatus::Refused(_)),
                "out-of-bounds edit #{i} must be Refused, got {status:?}"
            );
            assert_eq!(status, &r_p.command_results[i].1);
        }
        assert_eq!(r_h.world_hash, r_p.world_hash);
        assert_eq!(r_h.state_fingerprint, r_p.state_fingerprint);
    }
}
