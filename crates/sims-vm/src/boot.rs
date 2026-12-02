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
    Answer, Answers, BuyCursor, Callback, Interpreter, PanelMode, Player, Program, Shown,
    ShownSpecialPanel, SkippedFrame, SpecialPanelResponse, SpecialPanels, Stream, TickError,
    Update,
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

/// Anything that stops a boot, with a message that says where.
pub type BootError = Box<dyn std::error::Error + Send + Sync>;

/// Loads the localized default baby/character name from
/// `GameData/UIText.iff STR# 142` entry 5 (`0x44b0bf..0x44b0d6` -> `0x435f4e`).
pub fn default_character_name(install: &Install) -> String {
    read_default_character_name(install)
}

/// Loads the localized default baby/character name from
/// `GameData/UIText.iff STR# 142` entry 5 (`0x44b0bf..0x44b0d6` -> `0x435f4e`).
pub(crate) fn read_default_character_name(install: &Install) -> String {
    let Ok(path) = install.file("GameData/UIText.iff") else {
        return String::new();
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return String::new();
    };
    let Ok(iff) = sims_formats::iff::Iff::parse(bytes) else {
        return String::new();
    };
    let Some(chunk) = iff.get(b"STR#", 142) else {
        return String::new();
    };
    let Ok(table) = sims_formats::strings::StringTable::parse(iff.data(chunk)) else {
        return String::new();
    };
    table.get(4, 1).unwrap_or_default().to_owned()
}

/// Loads initial `(lot_name, lot_description)` for `lot_id` from the
/// neighborhood's `Houses/*Desc.iff` `STR# (2000 + lot_id)` entries 1 and 2
/// (`cWinEditLotInfo` at `0x50e14b..0x50e253`):
/// - `21..=30` (`0x15..=0x1e`): `DTDesc.iff` (Downtown)
/// - `40..=48` (`0x28..=0x30`): `VIDesc.iff` (Vacation Island)
/// - `81..=89` (`0x51..=0x59`): `STDesc.iff` (Studio Town)
/// - `90..=99` (`0x5a..=0x63`): `MTDesc.iff` (Magic Town)
/// - otherwise, only when `0x42b9e3` zoning is nonzero (lot 0 returns 1):
///   `NeighborhoodDesc.iff` (`0x50e19b..0x50e1b2`)
fn read_lot_info(house: &Path, lot_id: u32, zoning: Option<i32>) -> (String, String) {
    let Some(houses_dir) = house.parent() else {
        return (String::new(), String::new());
    };
    let desc_file = match lot_id {
        21..=30 => "DTDesc.iff",
        40..=48 => "VIDesc.iff",
        81..=89 => "STDesc.iff",
        90..=99 => "MTDesc.iff",
        _ if lot_id == 0 || zoning.unwrap_or(0) != 0 => "NeighborhoodDesc.iff",
        _ => return (String::new(), String::new()),
    };
    let path = houses_dir.join(desc_file);
    let Ok(bytes) = std::fs::read(&path) else {
        return (String::new(), String::new());
    };
    let Ok(iff) = sims_formats::iff::Iff::parse(bytes) else {
        return (String::new(), String::new());
    };
    let Ok(table_id) = u16::try_from(2000u32.saturating_add(lot_id)) else {
        return (String::new(), String::new());
    };
    let Some(chunk) = iff.get(b"STR#", table_id) else {
        return (String::new(), String::new());
    };
    let Ok(table) = sims_formats::strings::StringTable::parse(iff.data(chunk)) else {
        return (String::new(), String::new());
    };
    let name = table.get(0, 1).unwrap_or_default().to_owned();
    let desc = table.get(1, 1).unwrap_or_default().to_owned();
    (name, desc)
}

/// The level the house view shows: the ground.
/// Global 11: set by Special Effect's first state (0x44aad6), cleared
/// by the idle loop before the next update (0x46dacc).
const EFFECT_SHOWN: usize = 11;

const VIEW_LEVEL: i8 = 1;

/// Person data 70: the person's sign of the zodiac, 1 to 12, or 0 until
/// the interface works it out.
const SIGN: usize = 70;

/// When the house view draws a frame, as far as drawing writes the
/// simulation's state (`frame.rs`). The game's main loop and the window
/// system decide that, not the simulation, so it is an input here. Tick 0
/// means before the first tick.
///
/// The default, `0,1,2,3,33+30`, is what three captures of the original
/// running the Goth house recorded, with a hardware watchpoint on the
/// house view's draw guard (`docs/decisions/`): a frame before the
/// first lot update, after updates 1, 2 and 3 (many times while a dialog
/// waited), after update 33, and after every 30th update from there (63,
/// 93, ...). Frames write two things: the first frame that draws a
/// person places its animator (on this house, the frame after tick 33
/// draws person 259, made in tick 6), and every frame counts the rooms
/// that wait to be counted (0x4a8895). So the schedule changes the
/// state: with a frame after every tick, the rooms are counted sooner.
/// On this house that changes no state the captures hold through tick
/// 261, but it changes the rooms' state in between.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Frames {
    /// Ticks after which a frame is drawn.
    pub after: Vec<u32>,
    /// Repeating frames, as `(from, step)`: a frame after tick `from` and
    /// after every `step`th tick from it. `step` is at least 1.
    pub every: Vec<(u32, u32)>,
}

/// Result of [`Lot::refresh_visible_people`] (`0x4b1bda` -> `0x58da12(0)`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeopleRefresh {
    /// Number of visible people whose animators were refreshed.
    pub refreshed: usize,
    /// Sound events emitted by clip callbacks during the refresh.
    pub sounds: Vec<crate::SoundEvent>,
}

impl Default for Frames {
    fn default() -> Self {
        Self {
            after: vec![0, 1, 2, 3],
            every: vec![(33, 30)],
        }
    }
}

impl Frames {
    /// Reads a list such as `0,33+30`: a tick number draws a frame after
    /// that tick (0: before the first), `N+` after every tick from N on,
    /// and `N+S` after N and every S-th tick from there. A list may hold
    /// several of each. `none` draws no frame.
    pub fn parse(text: &str) -> Option<Self> {
        let mut frames = Self {
            after: Vec::new(),
            every: Vec::new(),
        };
        if text == "none" {
            return Some(frames);
        }
        for part in text.split(',') {
            match part.split_once('+') {
                Some((from, step)) => {
                    let step = if step.is_empty() {
                        1
                    } else {
                        step.parse().ok().filter(|&s| s > 0)?
                    };
                    frames.every.push((from.parse().ok()?, step));
                }
                None => frames.after.push(part.parse().ok()?),
            }
        }
        Some(frames)
    }

    /// Whether a frame is drawn after tick `tick`.
    pub fn after(&self, tick: u32) -> bool {
        self.after.contains(&tick)
            || self
                .every
                .iter()
                .any(|&(from, step)| tick >= from && (tick - from).is_multiple_of(step))
    }
}

/// What the load did, step by step, for reports.
#[derive(Debug, Clone, Default)]
pub struct LoadReport {
    /// Objects the house file saved, how many of them are people, and the
    /// tick count it saved.
    pub saved_objects: usize,
    pub saved_people: usize,
    pub saved_ticks: u32,
    /// Files linked.
    pub libraries: usize,
    /// Entries of the house's type table, and one line for each whose
    /// saved script signatures differ from the linked ones.
    pub types: usize,
    pub mismatches: Vec<String>,
    /// Step 4: controllers the resize created, and IDs it queued for
    /// removal.
    pub created: usize,
    pub queued: usize,
    /// Step 5: objects the first clear removed. Step 6: floor cells
    /// renumbered.
    pub removed: usize,
    pub renumbered: usize,
    /// Step 7: types whose scripts changed; then objects the second clear
    /// removed.
    pub changed: usize,
    pub cleared_again: usize,
    /// Step 6e: saved objects read, and the C runtime random numbers their
    /// constructors drew.
    pub read: usize,
    pub draws: u32,
    /// Step 8: controllers created among the saved objects, duplicates
    /// removed, and IDs then queued for removal.
    pub reconciled_created: usize,
    pub reconciled_removed: usize,
    pub queued_again: usize,
    /// Step 9: ground grid cells cleared.
    pub repaired: usize,
    /// Step 10: objects that changed room, and objects told the rooms
    /// changed.
    pub moved: usize,
    pub asked: usize,
    /// Step 11: queued removals dropped.
    pub dropped: usize,
    /// Step 12: the family selected and its house number.
    pub family: u16,
    pub house: u32,
    /// Step 13: objects to visit, objects visited and those reset.
    pub to_visit: usize,
    pub visited: usize,
    pub reset: usize,
    /// The step-13 visit that is not ported, if the load stopped there.
    pub stopped: Option<String>,
    /// Steps 14 to 22, when the load completed: whether the indicators
    /// were made, the Sim selected, and the rooms counted.
    pub finished: Option<Finished>,
}

/// The end of a completed load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finished {
    pub indicators_made: bool,
    pub sim: Option<u16>,
    pub counted: usize,
}

/// What the game holds when a lot loads straight after an open's pools
/// ([`Lot::load_after_pools`]).
#[derive(Debug, Clone, Default)]
pub struct Handoff {
    /// The skeletons, by name, whose files the game has already read, in exact
    /// open order so duplicate entries across already-opened catalogs preserve
    /// native first-registration order (`0x59f18c`, `0x59f34c`).
    pub skeletons_read: Vec<String>,
    /// Whether the two indicators' graphics roots already exist.
    pub indicators_made: bool,
    /// The running game the load goes on in, when lots came before it
    /// ([`crate::travel::HeldGame`]); `None` for a game's first load.
    pub game: Option<crate::travel::HeldGame>,
}

/// Preloaded catalog person types: `(resolved, unresolved_by_guid)`.
pub type PreloadedPeople = (People, BTreeMap<u32, String>);

/// Loads the native-ordered wardrobe for Make New Character (`0x44b151`) using
/// `pool`, converting lenient archive/catalog errors into the `Result` stored
/// in `Program::ordered_wardrobe`.
pub fn load_ordered_wardrobe(
    install: &Install,
    pool: &ArchivePool,
) -> Result<sims_content::ImportWardrobe, String> {
    match sims_content::ImportWardrobe::load_lenient_with_pool(install, pool) {
        Ok((ordered, errors)) if errors.is_empty() => Ok(ordered),
        Ok((_, errors)) => {
            let (file, error) = errors.into_iter().next().unwrap();
            Err(format!("{file} ({error})"))
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Pre-loaded content shared by a host (such as `sims-game`) so [`Lot::load_preloaded`]
/// reuses the same [`Install`], [`Neighborhood`], [`Index`], [`Catalog`],
/// [`Program`], [`Animations`], [`People`], [`Surfaces`], [`sims_content::Wardrobe`],
/// and [`sims_content::ImportWardrobe`] without scanning or parsing game archives twice.
///
/// Parallel stage results are passed as `Result`s so [`Lot::load_preloaded`]
/// checks every error at the exact original sequential point (`House::load` ->
/// `Program::link` -> `Neighborhood::zoning` -> `Animations::load` ->
/// `People::load_each` -> `icon_frames` -> `Surfaces::build` at step 6b).
pub struct PreloadedBoot<'a> {
    pub install: &'a Install,
    pub neighborhood: &'a Neighborhood,
    pub characters: Option<&'a Path>,
    pub index: &'a Index,
    pub catalog: Arc<Catalog>,
    pub pool: &'a ArchivePool,
    pub file: Option<House>,
    pub program: crate::Result<Program>,
    pub animations: sims_content::Result<Animations>,
    pub people: sims_content::Result<PreloadedPeople>,
    pub icon_frames: crate::Result<Option<BTreeMap<u16, i32>>>,
    pub wardrobe: sims_content::Wardrobe,
    pub ordered_wardrobe: Result<sims_content::ImportWardrobe, String>,
    pub surfaces: sims_content::Result<Surfaces>,
    pub default_character_name: String,
    pub view_centre: Option<[i8; 2]>,
}

/// Co-op state deferred across [`Lot::detach_coop_with_local_mode`] while a
/// blocking dialog holds the pre-tick world for replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct DeferredOfflineSync {
    pub(crate) manual_pause: bool,
    pub(crate) mode: Option<PanelMode>,
}

/// A booted house: its linked code, its catalog and its lot.
pub struct Lot {
    pub(crate) program: Program,
    /// Each object deleted outside a lot update, in deletion order: by an
    /// edit (Buy and Build Mode, their undo and redo, leaving Buy Mode) or
    /// by a co-op batch's commands and mode change. Each is a `0x87`
    /// (`0x441009`) the interface hears of ([`Lot::take_removed`]); an
    /// update's own are in [`Update::ui_effects`]. Neither saved nor
    /// hashed.
    pub(crate) removed: Vec<u16>,
    /// Transient simulator auto-save request (`cSimulator + 0xe0`, cleared on
    /// load/restore at `0x46cf41`, set at `0x46dc55`, drained and cleared at
    /// `0x46daa5..0x46dabf` -> `0x4f26cf`). Neither saved nor hashed.
    pub(crate) auto_save_requested: bool,
    pub(crate) fast: crate::program::ProgramFast,
    pub(crate) catalog: Arc<Catalog>,
    /// The floor and wall catalogs the load renumbered the lot's patterns
    /// by (load step 6b).
    pub(crate) surfaces: Surfaces,
    /// The architecture's prices (0x47b006) from the install and
    /// `surfaces`, which the day's statistics read
    /// ([`crate::daily`]).
    pub(crate) architecture_prices: crate::lifecycle::LotPrices,
    pub(crate) world: World,
    /// The motive constants, worked out at the first step: a load that
    /// runs no tick does not need them.
    pub(crate) tuning: Option<Tuning>,
    pub(crate) player: Answers,
    pub(crate) frames: Frames,
    /// Ticks run, and the lot's tick count when the first one started.
    pub(crate) ticks: u32,
    pub(crate) start: u32,
    pub(crate) load: LoadReport,
    /// Set when a tick or a frame failed. The lot is then as the failure
    /// left it, partway through a tick or a frame, so no later step runs.
    pub(crate) halted: bool,
    /// Play mode's own state ([`crate::play`]), used by
    /// [`Lot::step_play`] only.
    pub(crate) play: Play,
    /// Whether a dialog that offers a choice, with no answer left in the
    /// list given at load, waits for the player ([`Lot::wait_for_answers`])
    /// rather than halting the lot.
    pub(crate) asks: bool,
    /// The dialog the lot waits on, while it waits.
    pub(crate) asking: Option<Box<Asking>>,
    /// The special panel (`Dialog` kinds `5..=15`) the lot waits on, while it waits.
    pub(crate) asking_special_panel: Option<Box<AskingSpecialPanel>>,
    /// Registry special-panel slots (`cObjectRegistry +0xe8..=+0x10c`) carried
    /// across ticks (`0x451552`, `0x4413e1..0x442320`).
    pub(crate) special_panels: SpecialPanels,
    /// Queued player responses for special panels (`Dialog` kinds `5..=15`).
    pub(crate) special_panel_responses: VecDeque<SpecialPanelResponse>,
    /// The dialog is answered and the tick that showed it has not run
    /// again yet: the lot is as it was before that tick, so it takes no
    /// input until the next step.
    pub(crate) answered: bool,
    /// Whether the answered suspended tick had an active emergency
    /// (`!asking.world.fires.is_empty()`), kept until the tick replays so
    /// Buy/Build stay locked while replay is deferred (e.g. under pause).
    pub(crate) answered_emergency: bool,

    /// The house view's rotation, 0 to 3 ([`Lot::set_view_rotation`]).
    pub(crate) view_rotation: u8,
    /// The saved house's opening camera direction, 0 to 3
    /// ([`opening_rotation`]): the rotation that level 1's road-dash floor
    /// tiles (`10` and `11`) in `world` are oriented for (`0x4a8042`,
    /// `0x4a861f`, `0x4a87b1`–`0x4a87dc`).
    pub(crate) floor_rotation: u8,
    /// The tile at the house view's centre, if known
    /// ([`Lot::set_view_centre`]).
    pub(crate) view_centre: Option<[i8; 2]>,
    /// The view rotation and centre frozen when a tick paused on an
    /// unanswered dialog (`Stop::Asks`), so moving the camera while a
    /// dialog is showing does not alter the tick's replay once answered.
    pub(crate) replay_view: Option<(u8, Option<[i8; 2]>)>,
    /// The text entered in the last kind 3 text-prompt dialog
    /// (`0x451a6b..0x451a85` -> global `[0x6e4ac0]`).
    pub(crate) last_dialog_text: String,
    /// Catalog names assigned to characters created by Make New Character
    /// (`0x44b0a8..0x44b0fc`), keyed by new character GUID.
    pub(crate) character_names: BTreeMap<u32, String>,
    /// Localized fallback name from `GameData/UIText.iff STR# 142[5]` for
    /// empty kind-3 Make New Character submissions (`0x44b0bf..0x44b0d6`).
    pub(crate) default_character_name: String,
    /// Editable lot name (`cWinEditLotInfo`, `0x50e1f8..0x50e42c`), loaded
    /// from the neighborhood's `*Desc.iff` `STR# (2000 + lot_id)` and persisted
    /// in [`save::Saved`].
    pub(crate) lot_name: String,
    /// Editable lot description (`cWinEditLotInfo`, `0x50e1f8..0x50e42c`),
    /// loaded from `*Desc.iff` `STR# (2000 + lot_id)` and persisted in
    /// [`save::Saved`].
    pub(crate) lot_description: String,
    /// The world's hash as the load left it, which a save carries so it
    /// goes back only into a lot loaded from the same files
    /// ([`save`]).
    pub(crate) loaded: [u8; 32],
    /// Committed Buy Mode purchases available for Undo (`0x493259`, `0x4932fa`).
    /// Cleared when leaving a non-Live mode (`0x4cea5d` → `0x4933dc`) or
    /// restoring a save.
    pub(crate) buy_undo: Vec<crate::BuyPurchase>,
    /// Undone Buy Mode purchases available for Redo (`0x493338`).
    pub(crate) buy_redo: Vec<crate::BuyPurchase>,
    /// Detached Buy Mode objects whose history cleanup (`0x48c20e`) faulted,
    /// tracked so [`Lot::save`] and mode switches never leak them silently.
    pub(crate) buy_orphans: Vec<crate::BuyPurchase>,
    /// The single live Buy Mode cursor currently owned by this lot, enforcing
    /// native single-cursor ownership and preventing retired/cross-lot
    /// [`BuyCursor`] handles from touching objects owned by this lot.
    pub(crate) active_buy_cursor: Option<ActiveBuyCursor>,
    /// The trip the shell declined while the world could not drop it
    /// ([`Lot::set_declined_trip`]): the request stays in the world, but a
    /// save made to keep ([`Lot::save`]) drops it as
    /// [`Lot::cancel_trip_request`] would. A co-op snapshot or fork keeps
    /// it, as the peers' worlds hold it too.
    pub(crate) declined_trip: Option<sims_sim::TripRequest>,
    /// Committed Build Mode operations available for Undo.
    pub(crate) build_undo: Vec<crate::BuildHistory>,
    /// Undone Build Mode operations available for Redo.
    pub(crate) build_redo: Vec<crate::BuildHistory>,
    /// Chronological order of Buy vs Build entries on the Undo/Redo stacks.
    pub(crate) undo_order: Vec<HistoryKind>,
    pub(crate) redo_order: Vec<HistoryKind>,
    /// The single live Build Mode `"Wall Cursor"` (`0x00000439`) owned by this lot.
    pub(crate) active_wall_cursor: Option<crate::WallCursor>,
    /// When opened via [`crate::lifecycle::enter_lot`], records the store,
    /// neighborhood ID, neighborhood instance identity, and revision this lot
    /// was loaded from so Save & Leave rejects cross-store saves,
    /// cross-neighborhood saves, re-imported same-ID overwrites, and
    /// stale-revision overwrites. Cleared by [`Lot::restore`].
    pub(crate) neighborhood_origin: Option<NeighborhoodOrigin>,
    /// The host clock reading the next lot a trip from this lot loads
    /// seeds its random streams from, when that lot is not residential
    /// ([`Lot::set_host_clock`]). Taken by the trip; `None` is the port's
    /// stand-in, the house's saved tick count.
    pub(crate) host_clock: Option<u32>,
    /// The outfit rows this lot's commits wrote into character files since
    /// it loaded: what the files hold where [`Self::program`]'s profiles
    /// hold what they held at the load. No script reads it and no save
    /// holds it.
    pub(crate) committed_outfits: BTreeMap<u32, BTreeMap<usize, String>>,
    /// Optional co-op multiplayer VM context (`crate::coop`). `None` in
    /// single-player, preserving 100% bit-for-bit identical behavior.
    pub(crate) coop: Option<crate::coop::CoopVmContext>,
    /// Co-op manual pause and local panel mode deferred across
    /// [`Lot::detach_coop_with_local_mode`] when a blocking dialog had frozen
    /// `self.world`, applied as soon as the interrupted dialog tick finishes
    /// replaying offline.
    pub(crate) deferred_offline_sync: Option<DeferredOfflineSync>,
    /// Buy Mode `move_objects` cheat override (`false` by default). Does not
    /// affect normal simulation ticks.
    pub(crate) move_objects: bool,
    /// The Options panel's live picture-in-picture check box (options +4,
    /// `0x4cfe18`), which Special Effect reads at `0x44ab49`. On by
    /// default; a co-op lot runs with it on whatever this holds, so every
    /// player's scripts wait the same.
    pub(crate) live_pip: bool,
    /// Specific `(object_id, tree_id, node)` comparisons where the caller has
    /// established from a recording that the overlapped `code_owner`
    /// (`cObjectModule*`) pointer has a nonzero low 16-bit half
    /// ([`Lot::set_nonzero_low_pointer_checks`]). Empty by default; not
    /// serialized in [`Saved`].
    pub(crate) nonzero_low_pointer_checks: BTreeSet<(u16, u16, u16)>,
    /// Newly joined household members whose eager home-lot placement was
    /// deferred to a resuming departure tail expected to run Generic Sims Call
    /// routine 32. Placed and cleaned up automatically if the tail exits early
    /// without creating them; serialized in [`Saved`] (format 17+).
    pub(crate) deferred_joiners: Option<crate::travel::DeferredJoiners>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HistoryKind {
    Buy,
    Build,
}

/// Store-backed origin of a live [`Lot`] opened via [`crate::lifecycle::enter_lot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NeighborhoodOrigin {
    pub store_id: u128,
    pub neighborhood_id: String,
    pub instance_id: u128,
    pub revision: u64,
}

/// Process-wide monotonic token allocator for [`BuyCursor`] handles so no two
/// cursors across any [`Lot`] instances ever share a token.
static NEXT_BUY_CURSOR_TOKEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn alloc_buy_cursor_token() -> u64 {
    loop {
        let token = NEXT_BUY_CURSOR_TOKEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if token != 0 {
            return token;
        }
    }
}

/// Lifecycle state tracked by [`Lot`] for the active [`BuyCursor`] handle.
#[derive(Debug, Clone)]
pub(crate) struct ActiveBuyCursor {
    pub(super) token: u64,
    pub(super) cursor_lead: u16,
    pub(super) held_lead: u16,
    pub(super) existing: bool,
    pub(super) owned_ids: BTreeSet<u16>,
    pub(super) cursor: BuyCursor,
}

/// A dialog the lot waits on ([`Lot::asking`]). The tick that showed it
/// has not happened: the lot is as it was before that tick, and
/// [`Lot::answer`] then a step runs the tick again, which gives the
/// answer where the original waits for it (0x436da0).
#[derive(Debug, Clone)]
pub struct Asking {
    pub shown: crate::Shown,
    /// The lot partway through the tick, as it was when the dialog was
    /// shown: its record ([`sims_sim::World::dialogs`]) and the object
    /// that asked, for drawing the dialog. Not the lot's state.
    pub world: World,
    /// Runtime character names assigned by Make New Character up to the
    /// point this dialog was shown (`0x44b0a8..0x44b0fc`), so the UI
    /// presenter resolves `$Me` / `$Object` / `$Neighbor` / `$NameLocal`
    /// even when creation and the modal dialog happen on the same tick.
    pub character_names: BTreeMap<u32, String>,
}

/// The objects an interactive tick ([`Lot::wait_for_answers`]) goes back to
/// when a dialog or special panel stops it: the lot's objects as the tick
/// found them, kept apart from the rest of the snapshot so the scheduler can
/// reach them ([`crate::Interpreter`]'s countdown).
///
/// Most objects a tick touches only have their countdown go down. Copying
/// each of them to keep the old one costs more than the tick, so the
/// countdown changes an object the snapshot still shares in place, in both
/// maps ([`sims_sim::CowMap::get_mut_sharing`]), and the old registry word
/// is noted here. Going back puts the noted words back, newest first, which
/// leaves the snapshot's objects as they were before the tick, field for
/// field. Every other change copies the object as before.
#[derive(Debug)]
pub(crate) struct Rollback {
    objects: sims_sim::CowMap<u16, sims_sim::Object>,
    registry_words: Vec<(u16, Option<i32>)>,
}

impl Rollback {
    /// Takes the objects out of `snapshot`, a clone of the lot's world taken
    /// before the tick.
    fn take(snapshot: &mut World) -> Self {
        Self {
            objects: std::mem::take(&mut snapshot.objects),
            registry_words: Vec::new(),
        }
    }

    /// The scheduler's countdown of object `id` (`countdown` > 0) in the
    /// live `world` ([`crate::Interpreter`]'s pass).
    pub(crate) fn count_down(&mut self, world: &mut World, id: u16, countdown: i16) {
        let shared = world
            .objects
            .get_mut_sharing(&mut self.objects, &id, |object| {
                let word = object.registry_word;
                object.set_countdown(countdown - 1);
                word
            });
        if let Some((word, true)) = shared {
            self.registry_words.push((id, word));
        }
    }

    /// Puts the objects back into `snapshot` as the tick found them.
    fn restore(self, snapshot: &mut World) {
        let Self {
            mut objects,
            registry_words,
        } = self;
        for (id, word) in registry_words.into_iter().rev() {
            let object = objects
                .get_mut(&id)
                .expect("a noted object stays in the snapshot");
            object.registry_word = word;
        }
        snapshot.objects = objects;
    }
}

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

/// A special panel (`Dialog` kinds `5..=15`) the lot waits on
/// ([`Lot::asking_special_panel`]). The tick that showed it has not happened:
/// the lot is as it was before that tick, and [`Lot::answer_special_panel`]
/// then a step runs the tick again with the supplied [`SpecialPanelResponse`].
#[derive(Debug, Clone)]
pub struct AskingSpecialPanel {
    pub shown: ShownSpecialPanel,
    /// The lot partway through the tick when the special panel was requested,
    /// for rendering picker state (portraits, outfits, neighbors, lots). Not
    /// the lot's committed state.
    pub world: World,
}

/// How [`Lot::advance`] stopped: a failure, or a dialog / special panel that
/// waits for the player.
enum Stop {
    Step(StepError),
    Asks {
        tick: u32,
        shown: crate::Shown,
        character_names: BTreeMap<u32, String>,
    },
    AsksSpecialPanel {
        tick: u32,
        shown: ShownSpecialPanel,
    },
}

impl From<StepError> for Stop {
    fn from(error: StepError) -> Self {
        Self::Step(error)
    }
}

impl Stop {
    /// As a step's error, for a lot that does not wait for answers.
    fn into_step(self) -> StepError {
        match self {
            Self::Step(error) => error,
            Self::Asks { tick, .. } | Self::AsksSpecialPanel { tick, .. } => {
                StepError::Asking { tick }
            }
        }
    }
}

/// Why a special panel response was not taken ([`Lot::answer_special_panel`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecialPanelAnswerError {
    /// No special panel waits for a response.
    NotAsked,
    /// The response variant does not match the requested special panel kind.
    WrongResponse {
        expected_kind: u8,
        given: SpecialPanelResponse,
    },
}

impl std::fmt::Display for SpecialPanelAnswerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAsked => write!(f, "no special panel waits for a response"),
            Self::WrongResponse {
                expected_kind,
                given,
            } => write!(
                f,
                "special panel kind {expected_kind} does not accept response {given:?}"
            ),
        }
    }
}

impl std::error::Error for SpecialPanelAnswerError {}

/// Player adapter used by [`Lot`] to feed both ordinary dialog [`Answers`] and
/// queued [`SpecialPanelResponse`]s into [`Interpreter::lot_update_kept`].
struct LotPlayer<'a> {
    answers: &'a mut Answers,
    special_panels: &'a mut VecDeque<SpecialPanelResponse>,
    wait_for_books: bool,
}

impl Player for LotPlayer<'_> {
    fn answer(&mut self, shown: &Shown) -> Option<Answer> {
        self.answers.answer(shown)
    }

    fn special_panel(&mut self, shown: &ShownSpecialPanel) -> Option<SpecialPanelResponse> {
        if shown.request.is_dismiss_only() && !self.wait_for_books {
            if matches!(
                self.special_panels.front(),
                Some(SpecialPanelResponse::Dismissed)
            ) {
                return self.special_panels.pop_front();
            }
            return Some(SpecialPanelResponse::Dismissed);
        }
        self.special_panels.pop_front()
    }
}

/// Why an answer was not taken ([`Lot::answer`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerError {
    /// No dialog waits for an answer.
    NotAsked,
    /// The dialog does not offer that answer.
    NotOffered { answer: u8, offered: &'static [u8] },
}

impl std::fmt::Display for AnswerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAsked => write!(f, "no dialog waits for an answer"),
            Self::NotOffered { answer, offered } => {
                write!(f, "the dialog offers {offered:?}, not {answer}")
            }
        }
    }
}

impl std::error::Error for AnswerError {}

/// Why a step could not run, or stopped partway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepError {
    /// The load did not complete, so no tick can run.
    Incomplete,
    /// The install lacks the motive constants a tick needs.
    Tuning(String),
    /// An earlier step failed, leaving the lot partway through a tick or a
    /// frame; the lot is unchanged since.
    Halted,
    /// Tick `tick` shows a dialog that waits for the player
    /// ([`Lot::wait_for_answers`], [`Lot::asking`]). The lot is as it was
    /// before the tick, and is not halted: answer ([`Lot::answer`]) and
    /// step again.
    Asking { tick: u32 },
    /// The lot update of tick `tick` failed; the lot is as the failure
    /// left it. In play mode `update` holds what the step did before it
    /// failed: the errors caught in the objects' ticks, the frame before
    /// the first tick if it was skipped, and the sounds. It is None in
    /// strict mode.
    Tick {
        tick: u32,
        start: u32,
        error: String,
        update: Option<Box<Update>>,
    },
    /// The frame after tick `tick` (0: before the first) failed. After a
    /// tick, that tick's update ran first, and is here.
    Frame {
        tick: u32,
        error: String,
        update: Option<Box<Update>>,
    },
}

impl std::fmt::Display for StepError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Incomplete => write!(f, "ticks were asked for, but the load did not complete"),
            Self::Tuning(error) => write!(f, "{error}"),
            Self::Halted => write!(f, "an earlier step failed, so no more ticks run"),
            Self::Asking { tick } => {
                write!(
                    f,
                    "tick {tick} shows a dialog that waits for the player's answer"
                )
            }
            Self::Tick {
                tick, start, error, ..
            } => write!(
                f,
                "tick {tick}, the lot update that starts at tick count {start}, failed: {error}"
            ),
            Self::Frame { tick: 0, error, .. } => {
                write!(f, "the frame before tick 1 failed: {error}")
            }
            Self::Frame { tick, error, .. } => {
                write!(f, "the frame after tick {tick} failed: {error}")
            }
        }
    }
}

impl std::error::Error for StepError {}

/// What [`Lot::pie_menu`] lists: the entries offered, in the menu's
/// order, and the requests to the sound system the check trees made.
/// Picking an entry queues its action ([`Lot::pick`]).
#[derive(Debug, Clone)]
pub struct Menu {
    pub entries: Vec<crate::orders::MenuEntry>,
    pub sounds: Vec<crate::SoundEvent>,
}

/// What [`Lot::highlight`] did: the entry's action as the check left it,
/// and the check tree's requests to the sound system.
#[derive(Debug, Clone)]
pub struct Highlight {
    pub action: sims_formats::saved_objects::Interaction,
    pub sounds: Vec<crate::SoundEvent>,
}

/// Named BHAV executed synchronously on `World::event_owner` when clicking
/// `cTutorialIcon` (`0x4ffefa` -> `0x444c73` -> `0x452bed`, string at
/// `0x6c3ce8`).
pub const SHOW_SITUATION_INFO_TREE: &str = "show situation info";

/// What [`Lot::trigger_event_owner_icon`] did: whether the event owner had a
/// `"show situation info"` tree that ran, plus any presentation side effects.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct EventIconTrigger {
    pub ran: bool,
    pub sounds: Vec<crate::SoundEvent>,
    pub ui_effects: Vec<crate::UiEffectEvent>,
    pub masks_rebuilt: u8,
    pub non_modal_shown: Vec<u16>,
}

/// What [`Lot::cancel`] did: whether the press counts, and the trees'
/// requests to the sound system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cancelled {
    pub counts: bool,
    pub sounds: Vec<crate::SoundEvent>,
}

/// Why a player's order was not queued or the pie menu not listed
/// ([`Lot::queue_interaction`], [`Lot::pie_menu`], [`Lot::pick`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrderError {
    /// The load did not complete.
    Incomplete,
    /// An earlier step failed and halted the lot.
    Halted,
    /// The lot waits for the player to answer a dialog ([`Lot::asking`]);
    /// as in the original, nothing else is taken until it is answered.
    Asking,
    /// The order names no such person or interaction, or the queue fails
    /// on something it does not port.
    Refused(crate::Fault),
}

impl std::fmt::Display for OrderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Incomplete => write!(f, "the load did not complete"),
            Self::Halted => write!(f, "an earlier step failed, so the lot takes no orders"),
            Self::Asking => write!(f, "the lot waits for the player to answer a dialog"),
            Self::Refused(fault) => write!(f, "the order was refused: {fault}"),
        }
    }
}

impl std::error::Error for OrderError {}

/// Whether the lot is residential, as the idle loop asks (`0x40745f`):
/// its zoning (`0x42b9e3`, by the lot number in global 10; lot 0 is 1)
/// is 1.
pub(crate) fn residential(world: &World, program: &Program) -> bool {
    let lot = world.globals.get(10).copied().unwrap_or(0);
    lot_zoning(program, lot) == Some(1)
}

pub(crate) fn lot_zoning(program: &Program, lot: i16) -> Option<i32> {
    if lot == 0 {
        Some(1)
    } else {
        program.zoning.get(&lot).copied()
    }
}

/// Registers skeletons (and their indexed catalog entries) that a prior
/// running-game handoff had already opened via `0x59f087`, so loading the
/// next lot does not trigger duplicate lazy catalog reads or CRT RNG draws.
pub(crate) fn apply_handoff_skeletons(
    program: &Program,
    world: &mut World,
    skeletons_read: &[String],
) -> Result<(), String> {
    for name in skeletons_read {
        let files: BTreeSet<&String> = program
            .people
            .skeletons
            .values()
            .filter(|skeleton| skeleton.name.eq_ignore_ascii_case(name))
            .map(|skeleton| &skeleton.file)
            .collect();
        let [file] = files.into_iter().collect::<Vec<_>>()[..] else {
            return Err(format!(
                "0x598af7: the handoff's skeleton {name:?} is not in exactly one file"
            ));
        };
        world.skeleton_files.insert(file.clone());
        if let Some((items, _)) = program.people.indexed_catalogs.get(file) {
            for item in items {
                if !program.people.skeletons_by_name.contains_key(&item.name)
                    && !world.loaded_indexed_skeletons.contains_key(&item.name)
                {
                    world
                        .loaded_indexed_skeletons
                        .insert(item.name.clone(), Some(file.clone()));
                }
            }
        }
        if let Some((suits, _)) = program.people.indexed_suit_catalogs.get(file) {
            let catalog_bones = program.people.indexed_suit_head_bones.get(file);
            for (app_name, has_head) in suits {
                if !program.people.eager_suits.contains(app_name)
                    && !world.loaded_indexed_suits.contains_key(app_name)
                {
                    world
                        .loaded_indexed_suits
                        .insert(app_name.clone(), Some(*has_head));
                    world.loaded_indexed_suit_catalogs.insert(
                        app_name.clone(),
                        sims_content::canonical_catalog_location(file),
                    );
                    if let Some(bones) = catalog_bones.and_then(|m| m.get(app_name)) {
                        world
                            .loaded_indexed_suit_bones
                            .insert(app_name.clone(), bones.clone());
                    }
                    if !program.people.indexed_suits.contains_key(app_name)
                        && !world.runtime_added_suits.contains(app_name)
                    {
                        world.runtime_added_suits.push(app_name.clone());
                    }
                }
            }
        }
    }
    Ok(())
}

/// Reads a house's simulator state onto the lot being loaded, as `0x46cfb3`
/// does: the saved state ([`World::read_simulator`]), then, on a lot not
/// zoned residential (asked with the saved global 10), both random streams
/// reseeded from the host clock ([`World::seed_from_host_clock`]).
///
/// The port's stand-in for the clock is the house's saved tick count, read
/// twice: the two native readings are a call apart and almost always
/// equal. A reading from state the save holds keeps the load replayable;
/// that it is the tick count is a substitute, as Make New Character's
/// GUID clock is (`primitives::make_character`).
///
/// `host_clock`, when given, is the reading itself (both of them), as a
/// recording of the original logged it: [`Lot::set_host_clock`].
pub(crate) fn read_simulator(
    world: &mut World,
    simulator: &sims_formats::lot::Simulator,
    program: &Program,
    host_clock: Option<u32>,
) {
    world.read_simulator(simulator);
    if !residential(world, program) {
        let clock = host_clock.unwrap_or(simulator.ticks);
        world.seed_from_host_clock([clock, clock]);
    }
}

/// The rotation a house opens at: the camera direction its file saved
/// (`HOUS 0`, `0x4a87b1`–`0x4a87dc`), as the render track opens the view
/// (`sims_render::open_house`). On load, the original calls `0x4a7dfe` at
/// `0x4a861f` with `force_no_swap = 1`, which turns the scene
/// (`[0x6e5528] + 0x84` via `0x4791a6`) to that direction without swapping
/// road-dash floors.
pub fn opening_rotation(file: &House) -> u8 {
    file.view
        .as_ref()
        .map_or(0, |v| (v.camera_direction & 3) as u8)
}

impl Lot {
    /// Gives the host clock reading (`timeGetTime`, milliseconds) the next
    /// lot a trip from this lot loads reads when that lot is not zoned
    /// residential: the original seeds both of that lot's random streams
    /// from it (`0x46d0d3`, `0x46d0db`; [`World::seed_from_host_clock`]).
    /// A recording of the original logs it; without one, the port stands
    /// in the destination's saved tick count. The departure takes it.
    pub fn set_host_clock(&mut self, reading: Option<u32>) {
        self.host_clock = reading;
    }

    /// Records the exact `(object_id, tree_id, node)` zero-tests where the
    /// caller has established from a recording that the overlapped
    /// `code_owner` (`cObjectModule*`) pointer has a nonzero low 16-bit half.
    /// Empty by default, keeping all low-half zero-tests on uninitialized
    /// locals trapping as unknown. This single-player replay override is not
    /// propagated to lockstep co-op interpreters so peers cannot diverge on
    /// unshared local state.
    pub fn set_nonzero_low_pointer_checks(&mut self, checks: BTreeSet<(u16, u16, u16)>) {
        self.nonzero_low_pointer_checks = checks;
    }

    /// Sets the C runtime's generator (`rand`'s state) as earlier play left
    /// it. The original keeps it in the game thread's runtime data, not in
    /// the lot, so a lot a trip from this one loads goes on from it.
    pub fn set_crt_rng(&mut self, crt: sims_core::CrtRng) {
        self.world.crt_rng = crt;
    }

    /// Sets the action serial (0x6e4904) as earlier play left it: the
    /// number the next action made is one above. The original keeps it in
    /// the game, not the lot, so it goes on across lots (a trip carries it,
    /// [`crate::travel`]) and a save holds only the numbers of the actions
    /// it keeps, which a load raises the serial to. A recording of the
    /// original logs it. A serial below the numbers the lot's actions
    /// already have is raised to the largest, as a load's read would.
    pub fn set_action_serial(&mut self, serial: i32) {
        self.world.action_serial = serial;
        crate::objects::raise_action_serial(&mut self.world, &[]);
    }

    /// Gives the lot the instance lists of the types in `types`, for a lot
    /// loaded from a save in a running game whose earlier play asked for
    /// those types' instances (Set To Next mode 4). The original keeps the
    /// lists in the game, not the lot ([`World::reread_instance_lists`]): a
    /// load appends the objects it reads to them, in registration order,
    /// where a list made afresh holds them in ID order. A trip carries the
    /// lists the game has made to every lot after ([`crate::travel`]), but
    /// a house file holds none, so a host replaying a recording of the
    /// original that starts from one names the types the play before it
    /// made lists of here, on the lot it loads. A recording shows them only by what its scripts
    /// pick.
    ///
    /// Call it on the lot as loaded, before its first step: the lists are
    /// built from the registration order, where an object made since the
    /// load sits at the head, not after the objects the load read.
    pub fn hold_instance_lists(&mut self, types: &[u32]) {
        self.world.reread_instance_lists(types.iter().copied(), &[]);
    }

    /// Records `trip` as the trip a script asked for with Generic Sims Call
    /// 17 ([`World::trip_request`]), for a lot loaded from a save taken
    /// after the call wrote its tokens and before the departure carried it
    /// out ([`crate::travel::depart_from_request`]). The original keeps the
    /// request in the game object (0x4fc713's fields), which no house file
    /// holds.
    ///
    /// The request is taken to have no tree behind it, as an API's routine
    /// 17 has none: the trip home does the tail's work
    /// ([`sims_sim::World::trip_request_tail`]). A request a tree asked is
    /// [`Lot::set_trip_request_from_tree`]'s.
    pub fn set_trip_request(&mut self, trip: Option<sims_sim::TripRequest>) {
        self.world.trip_request = trip;
        self.world.trip_request_tail = None;
    }

    /// [`Lot::set_trip_request`] for a request a tree the caller is still
    /// running asked (Generic Sims Call 17 in a frame), as in a save taken
    /// right after the original's call: the rest of that tree, on the
    /// caller's stack, is the tail the trip home runs
    /// ([`sims_sim::World::trip_request_tail`]). The frame that asked is
    /// taken to be the one the caller runs now; a caller with no frame
    /// leaves the request with no tree behind it.
    pub fn set_trip_request_from_tree(&mut self, trip: sims_sim::TripRequest) {
        self.world.trip_request_tail = self
            .world
            .objects
            .get(&trip.caller)
            .and_then(sims_sim::TripTail::running);
        self.world.trip_request = Some(trip);
    }

    /// The neighborhood revision this lot's store commits are fenced on:
    /// the one it was opened at, or its last commit's. `None` for a lot
    /// not opened from a store, or replaced by a restore.
    pub fn neighborhood_revision(&self) -> Option<u64> {
        self.neighborhood_origin
            .as_ref()
            .map(|origin| origin.revision)
    }

    /// The version a character-file edit must compare against for this lot.
    pub fn neighborhood_version_in(
        &self,
        store: &sims_sim::neighborhood_store::NeighborhoodStore,
        neighborhood_id: &str,
    ) -> Option<(u128, u64)> {
        let origin = self.neighborhood_origin.as_ref()?;
        (origin.store_id == store.store_id() && origin.neighborhood_id == neighborhood_id)
            .then_some((origin.instance_id, origin.revision))
    }

    /// Follows a checked character-file commit for this lot's current origin.
    pub fn follow_character_file_commit(
        &mut self,
        store: &sims_sim::neighborhood_store::NeighborhoodStore,
        neighborhood_id: &str,
        before: (u128, u64),
        after: (u128, u64),
    ) {
        if self.neighborhood_version_in(store, neighborhood_id) == Some(before)
            && let Some(origin) = self.neighborhood_origin.as_mut()
        {
            (origin.instance_id, origin.revision) = after;
        }
    }

    /// Loads the house file `house` (inside a neighborhood's `Houses`
    /// directory) from the install at `root`. `answers` answers, in order,
    /// the dialogs that offer a choice; a dialog with one button takes
    /// none. The frame before the first tick is not drawn yet; the first
    /// [`Lot::step`] draws it when `frames` asks for one.
    ///
    /// The game is taken to have just started: nothing has drawn from the
    /// C runtime's generator, which is at state 1, as no recording has
    /// seen it seeded. [`Lot::load_with`] takes it as earlier play left it.
    pub fn load(
        root: &Path,
        house: &Path,
        answers: &[u8],
        frames: Frames,
    ) -> Result<Self, BootError> {
        Self::load_with(root, house, answers, frames, CrtRng::from_state(1))
    }

    /// [`Lot::load`] with the tile at the house view's centre known from
    /// the start ([`Lot::set_view_centre`]): the load's own steps (the
    /// objects' visits, the selection, the frame before the first tick)
    /// see it too.
    pub fn load_viewed(
        root: &Path,
        house: &Path,
        answers: &[u8],
        frames: Frames,
        view_centre: Option<[i8; 2]>,
    ) -> Result<Self, BootError> {
        let directory = house
            .parent()
            .and_then(Path::parent)
            .ok_or("the house file must be inside a neighborhood's Houses directory")?;
        let neighborhood = Neighborhood::open(directory)?;
        Self::boot(
            root,
            neighborhood,
            house,
            answers,
            frames,
            CrtRng::from_state(1),
            &BTreeSet::new(),
            None,
            view_centre,
        )
    }

    /// [`Lot::load`] with the C runtime's generator (`World::crt_rng`)
    /// starting at `crt`: after a neighborhood's first open, for one,
    /// whose import and pools draw from it.
    ///
    /// `crt` is the state from which this load's own draws reach the
    /// original's entry state. Those include the 64 draws of making the
    /// two indicator objects (`Interpreter::create_indicators`), which the
    /// original may already have made before its lot load starts. So
    /// `crt` need not be the original's state at any one point before its
    /// load, and passing that state instead would replay those draws.
    pub fn load_with(
        root: &Path,
        house: &Path,
        answers: &[u8],
        frames: Frames,
        crt: CrtRng,
    ) -> Result<Self, BootError> {
        Self::load_with_frame_tree_bits(root, house, answers, frames, crt, &BTreeSet::new())
    }

    /// [`Lot::load_with`] with the tree bits the original's frame arena
    /// held where the load reads each saved frame (0x4746e4), as
    /// (saved object ID, zero-based frame index). The house file does
    /// not carry them: see
    /// [`Interpreter::read_objects_with_frame_tree_bits`].
    pub fn load_with_frame_tree_bits(
        root: &Path,
        house: &Path,
        answers: &[u8],
        frames: Frames,
        crt: CrtRng,
        frame_tree_bits: &BTreeSet<(u16, usize)>,
    ) -> Result<Self, BootError> {
        let directory = house
            .parent()
            .and_then(Path::parent)
            .ok_or("the house file must be inside a neighborhood's Houses directory")?;
        let neighborhood = Neighborhood::open(directory)?;
        Self::boot(
            root,
            neighborhood,
            house,
            answers,
            frames,
            crt,
            frame_tree_bits,
            None,
            None,
        )
    }

    /// [`Lot::load_with_frame_tree_bits`] with the neighborhood already
    /// open and what the game holds before the load (`handoff`): a lot
    /// loaded in a game that played other lots first
    /// ([`Handoff::game`]).
    #[allow(clippy::too_many_arguments)]
    pub fn load_in_game(
        root: &Path,
        neighborhood: Neighborhood,
        house: &Path,
        answers: &[u8],
        frames: Frames,
        crt: CrtRng,
        frame_tree_bits: &BTreeSet<(u16, usize)>,
        handoff: &Handoff,
    ) -> Result<Self, BootError> {
        Self::boot(
            root,
            neighborhood,
            house,
            answers,
            frames,
            crt,
            frame_tree_bits,
            Some(handoff),
            None,
        )
    }

    /// [`Lot::load`] with the neighborhood already open, as opening it
    /// left it ([`crate::neighborhood_open::open_neighborhood`]). Its
    /// records and families come from `neighborhood` and its people's
    /// files from that neighborhood's `Characters` directory.
    pub fn load_in(
        root: &Path,
        neighborhood: Neighborhood,
        house: &Path,
        answers: &[u8],
        frames: Frames,
    ) -> Result<Self, BootError> {
        Self::load_in_with(
            root,
            neighborhood,
            house,
            answers,
            frames,
            CrtRng::from_state(1),
        )
    }

    /// [`Lot::load_in`] with the C runtime's generator starting at `crt`,
    /// as [`Lot::load_with`] takes it.
    pub fn load_in_with(
        root: &Path,
        neighborhood: Neighborhood,
        house: &Path,
        answers: &[u8],
        frames: Frames,
        crt: CrtRng,
    ) -> Result<Self, BootError> {
        Self::boot(
            root,
            neighborhood,
            house,
            answers,
            frames,
            crt,
            &BTreeSet::new(),
            None,
            None,
        )
    }

    /// [`Lot::load_in_with`] straight after an open's pools
    /// ([`crate::neighborhood_open::open_neighborhood`]), from the C
    /// runtime state they leave. What the game already holds then is
    /// given as `handoff`, not assumed: which skeleton files it has read
    /// (0x598af7 skips a file already read; that none was cleared, as
    /// 0x5a38b3 can, is assumed), and whether the two indicators
    /// exist, whose graphics roots draw 64 numbers when made (0x445e4a,
    /// 0x595d65). The lot still makes its indicator objects; with
    /// `indicators_made`, their draws are not charged again.
    ///
    /// Both are inputs from a recording, not ported: which callback ran
    /// the Townies and tourists, and what it did before them, is not
    /// traced. Track 2's run 2 fits an adult skeleton read and the
    /// indicators made (`20261120-neighborhood-open-replays-five-pools.md`).
    pub fn load_after_pools(
        root: &Path,
        neighborhood: Neighborhood,
        house: &Path,
        answers: &[u8],
        frames: Frames,
        crt: CrtRng,
        handoff: &Handoff,
    ) -> Result<Self, BootError> {
        Self::boot(
            root,
            neighborhood,
            house,
            answers,
            frames,
            crt,
            &BTreeSet::new(),
            Some(handoff),
            None,
        )
    }

    /// Boots `house` from already-loaded content ([`PreloadedBoot`]), skipping
    /// duplicate `Install`, `Index`, `Catalog`, `Program`, `Animations`,
    /// `People`, `Wardrobe`, and `Surfaces` loading while running the exact
    /// original lot load sequence.
    pub fn load_preloaded(
        house: &Path,
        answers: &[u8],
        frames: Frames,
        preloaded: PreloadedBoot<'_>,
    ) -> Result<Self, BootError> {
        let view_centre = preloaded.view_centre;
        Self::boot_preloaded(
            house,
            answers,
            frames,
            CrtRng::from_state(1),
            &BTreeSet::new(),
            None,
            view_centre,
            preloaded,
        )
    }

    /// Opt-in clean-room boot for a standalone `open-pack/` staged directory
    /// with zero commercial EA/Maxis assets (no commercial `.skn`/`.cmx` avatar
    /// catalogs or `GameData/UIText.iff` required).
    ///
    /// Synthesizes minimal single-bone clean-room skeletons for any `kind == 2`
    /// clean-room character definitions in the staged catalog and delegates to
    /// [`Lot::boot_preloaded`], leaving all Complete Collection boot paths
    /// untouched.
    pub fn load_open_pack(
        root: &Path,
        house: &Path,
        answers: &[u8],
        frames: Frames,
    ) -> Result<Self, BootError> {
        let install = Install::detect(root)?;
        let neighborhood_dir = house
            .parent()
            .and_then(Path::parent)
            .ok_or("the house file is not in a Houses folder")?;
        let neighborhood = Neighborhood::open(neighborhood_dir)?;
        let pool = ArchivePool::new();
        let mut index = Index::build(&install)?;
        let characters = neighborhood.characters()?;
        if let Some(characters) = &characters {
            index.add_characters(characters)?;
        }
        let catalog = Arc::new(Catalog::build_with_pool(&index, &pool)?);
        let file = House::load(house, &catalog)?;
        let program_res = Program::link_with_pool(
            &index,
            &catalog,
            catalog.objects.iter().map(|o| o.guid),
            &pool,
        );
        let animations_res = Animations::load_with_pool(&install, &index, &pool);
        let surfaces_res = Surfaces::build_with_pool(&install, &pool);

        // Synthesize minimal clean-room skeletons for open-pack Sims.
        let mut people = People::default();
        let clean_skeleton = sims_content::Skeleton {
            name: "open_sim".to_owned(),
            file: "open-pack/open_sim.skel".to_owned(),
            place: 0,
            scales: vec![vec![0]],
            bones: Vec::new(),
        };
        people
            .skeletons_by_name
            .insert("open_sim".to_owned(), clean_skeleton.clone());
        for obj in catalog.objects.iter().filter(|o| o.kind == 2) {
            people.skeletons.insert(obj.guid, clean_skeleton.clone());
            people
                .skeleton_names
                .insert(obj.guid, "open_sim".to_owned());
            people.profiles.entry(obj.guid).or_default();
        }

        let wardrobe = match sims_content::Assets::scan(&install.root) {
            Ok(assets) => sims_content::Wardrobe::load_with_pool(&assets, &pool),
            Err(error) => sims_content::Wardrobe::unread(error),
        };
        let ordered_wardrobe = load_ordered_wardrobe(&install, &pool);

        Self::boot_preloaded(
            house,
            answers,
            frames,
            CrtRng::from_state(1),
            &BTreeSet::new(),
            None,
            None,
            PreloadedBoot {
                install: &install,
                neighborhood: &neighborhood,
                characters: characters.as_deref(),
                index: &index,
                catalog,
                pool: &pool,
                file: Some(file),
                program: program_res,
                animations: animations_res,
                people: Ok((people, BTreeMap::new())),
                icon_frames: Ok(None),
                wardrobe,
                ordered_wardrobe,
                surfaces: surfaces_res,
                default_character_name: "Sim".to_owned(),
                view_centre: None,
            },
        )
    }

    /// The load itself, with every input the loaders above take.
    #[allow(clippy::too_many_arguments)]
    fn boot(
        root: &Path,
        neighborhood: Neighborhood,
        house: &Path,
        answers: &[u8],
        frames: Frames,
        crt: CrtRng,
        frame_tree_bits: &BTreeSet<(u16, usize)>,
        handoff: Option<&Handoff>,
        view_centre: Option<[i8; 2]>,
    ) -> Result<Self, BootError> {
        let install = Install::detect(root)?;
        let pool = ArchivePool::new();

        // Stage A: build Index+Catalog alongside install-only loaders that do
        // not depend on Index or Catalog. Errors are deferred until their
        // original sequential check points in `boot_preloaded`.
        let (
            index_and_catalog,
            registry_res,
            surfaces_res,
            wardrobe,
            ordered_wardrobe,
            icon_frames_res,
            default_name,
        ) = std::thread::scope(|scope| {
            let idx_handle = scope.spawn(
                || -> Result<(Option<std::path::PathBuf>, Index, Catalog), BootError> {
                    let mut index = Index::build(&install)?;
                    let characters = neighborhood.characters()?;
                    if let Some(characters) = &characters {
                        index.add_characters(characters)?;
                    }
                    let catalog = Catalog::build_with_pool(&index, &pool)?;
                    Ok((characters, index, catalog))
                },
            );
            let reg_handle = scope.spawn(|| AvatarRegistry::load_with_pool(&install, &pool));
            let surf_handle = scope.spawn(|| Surfaces::build_with_pool(&install, &pool));
            let ward_handle = scope.spawn(|| match sims_content::Assets::scan(&install.root) {
                Ok(assets) => sims_content::Wardrobe::load_with_pool(&assets, &pool),
                Err(error) => sims_content::Wardrobe::unread(error),
            });
            let ordered_ward_handle = scope.spawn(|| load_ordered_wardrobe(&install, &pool));
            let icon_handle = scope.spawn(|| crate::program::icon_frames(&install));
            let name = read_default_character_name(&install);
            (
                idx_handle
                    .join()
                    .expect("boot index/catalog worker panicked"),
                reg_handle.join().expect("boot registry worker panicked"),
                surf_handle.join().expect("boot surfaces worker panicked"),
                ward_handle.join().expect("boot wardrobe worker panicked"),
                ordered_ward_handle
                    .join()
                    .expect("boot ordered_wardrobe worker panicked"),
                icon_handle
                    .join()
                    .expect("boot icon_frames worker panicked"),
                name,
            )
        });

        let (characters, index, catalog) = index_and_catalog?;
        let catalog = Arc::new(catalog);
        // Check `House::load` right after `Catalog::build`, matching the
        // original boot sequence before any Program/Animation/People/Surface errors.
        let file = House::load(house, &catalog)?;

        // Stage B: link Program, load Animations, and resolve person types in
        // parallel now that Index, Catalog, and AvatarRegistry are ready.
        let (program_res, animations_res, people_res) = std::thread::scope(|scope| {
            let prog_handle = scope.spawn(|| {
                // The original has every definition registered, and the resize
                // step walks them all, so the whole catalog is linked.
                Program::link_with_pool(
                    &index,
                    &catalog,
                    catalog.objects.iter().map(|o| o.guid),
                    &pool,
                )
            });
            let anim_handle = scope.spawn(|| Animations::load_with_pool(&install, &index, &pool));
            let person_types = catalog
                .objects
                .iter()
                .filter(|o| o.kind == 2)
                .map(|o| o.guid);
            // Every person type's skeleton and appearance, for the people a
            // script makes. A type whose skeleton cannot be chosen is left
            // out; making a person of it fails.
            let people_res = People::load_each_with_registry_result(
                &index,
                &catalog,
                person_types,
                registry_res,
                &pool,
            );
            (
                prog_handle.join().expect("boot program worker panicked"),
                anim_handle.join().expect("boot animations worker panicked"),
                people_res,
            )
        });

        Self::boot_preloaded(
            house,
            answers,
            frames,
            crt,
            frame_tree_bits,
            handoff,
            view_centre,
            PreloadedBoot {
                install: &install,
                neighborhood: &neighborhood,
                characters: characters.as_deref(),
                index: &index,
                catalog,
                pool: &pool,
                file: Some(file),
                program: program_res,
                animations: animations_res,
                people: people_res,
                icon_frames: icon_frames_res,
                wardrobe,
                ordered_wardrobe,
                surfaces: surfaces_res,
                default_character_name: default_name,
                view_centre,
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn boot_preloaded(
        house: &Path,
        answers: &[u8],
        frames: Frames,
        crt: CrtRng,
        frame_tree_bits: &BTreeSet<(u16, usize)>,
        handoff: Option<&Handoff>,
        view_centre: Option<[i8; 2]>,
        preloaded: PreloadedBoot<'_>,
    ) -> Result<Self, BootError> {
        let PreloadedBoot {
            install,
            neighborhood,
            characters,
            index,
            catalog,
            pool: _,
            file,
            program,
            animations,
            people,
            icon_frames,
            wardrobe,
            ordered_wardrobe,
            surfaces: surfaces_res,
            default_character_name,
            view_centre: _,
        } = preloaded;

        let file = match file {
            Some(file) => file,
            None => House::load(house, &catalog)?,
        };
        let view_rotation = opening_rotation(&file);
        // A load in a running game keeps what that game holds.
        let context = handoff.and_then(|handoff| handoff.game.as_ref()).map_or(
            Context::COMPLETE_COLLECTION,
            crate::travel::HeldGame::context,
        );
        let mut program = program?;
        program.zoning = neighborhood.zoning(context.expansions)?;
        program.expansions = context.expansions;
        // The types registered from the neighborhood's Characters folder,
        // which the original registers with kind 1 (0x424a8b, 0x43c228).
        program.characters = catalog
            .objects
            .iter()
            .map(|o| o.guid)
            .filter(|&guid| {
                catalog.object(guid).is_some_and(|o| {
                    index.mounts[index.resources[o.resource].mount].path == Index::CHARACTERS
                })
            })
            .collect();
        program.animations = animations?;
        let (catalog_people, unresolved_people) = people?;
        program.people = catalog_people;
        program.icon_frames = icon_frames?;
        program.wardrobe = Some(wardrobe);
        program.ordered_wardrobe = Some(ordered_wardrobe);
        if let Some(characters) = characters {
            program.character_files = crate::program::character_files(index, characters);
        }
        let mut world = World::empty();
        world.crt_rng = crt;
        let mut load = LoadReport::default();
        let surfaces;
        {
            let interpreter = Interpreter {
                view_rotation,
                view_centre,
                // `0x42a2b4..0x42a2e5`: during load after `clear_family()` and
                // on unoccupied lots, `game + 0x10` holds an empty family.
                active_family: Some(&[]),
                ..Interpreter::new(&program, &catalog, Stream::Global)
            };
            // The lot the game holds before the load: empty, with the
            // neighborhood's people, the type attributes the neighborhood
            // saved and the two indicator objects; and the skeleton files
            // the game has read by then.
            world
                .skeleton_files
                .extend(crate::objects::read_before_the_first_load(&program.people));
            if let Some(game) = handoff.and_then(|handoff| handoff.game.as_ref()) {
                game.carry_into(&mut world);
            }
            if let Some(skeletons) = handoff.map(|handoff| handoff.skeletons_read.as_slice()) {
                apply_handoff_skeletons(&program, &mut world, skeletons)?;
            }
            world.read_neighbors(
                neighborhood,
                &sims_sim::neighbors::registry(index, &catalog),
            )?;
            let removed_families = world.delete_empty_families();
            world.type_attributes = program.type_attributes(&catalog)?.into();
            // A game that ran lots before holds its own type attributes,
            // not the neighborhood file's.
            if let Some(game) = handoff.and_then(|handoff| handoff.game.as_ref()) {
                game.give_type_attributes(&mut world.type_attributes)?;
            } else if let Some(saved) = &neighborhood.type_attributes {
                world.read_type_attributes(saved);
            }
            let before_indicators = world.crt_rng;
            interpreter.create_indicators(&mut world)?;
            if handoff.is_some_and(|handoff| handoff.indicators_made) {
                // The factory called above builds both graphics roots
                // (0x595d65); the handoff says that happened before.
                world.crt_rng = before_indicators;
            }
            // The load steps, in the original's order.
            read_simulator(&mut world, &file.simulator, &program, None);
            // With the simulator state, the house file's model gives the
            // house's usage counts (0x416568).
            world.read_house_model(
                file.model
                    .as_ref()
                    .ok_or("the house file has no HOUS 1 chunk, which holds its model")?,
            );
            world.apply_context(context)?;
            // Step 5 (`0x415e20..0x415e67`): shrink the bare lot to the house's
            // requested size, rebuild its bare-lot rooms and tile flags
            // (`0x415e48`), and reconcile lot-wide controllers before clearing.
            // Vacation lots (40..=48) run `Find Location For` inside controller
            // init here, which reads the bare-lot room map and architecture
            // arrays (`0, 1/101, 2/102, 3/103, 8/108`) that 1.91 holds from
            // startup.
            let requested = match world.globals.get(23).copied().unwrap_or(0) {
                0 => sims_sim::FULL_SIZE,
                size => size,
            };
            if requested >= 4 && requested < world.size {
                let full = usize::from(sims_sim::FULL_SIZE as u16);
                let bare = |stride, fill| sims_formats::lot::Array {
                    width: full,
                    height: full,
                    stride,
                    encoding: 0,
                    data: vec![fill; full * full * stride],
                };
                for (id, stride, fill) in [
                    (0u16, 4usize, 0u8),
                    (1, 2, 0),
                    (2, 14, 0),
                    (3, 2, 0),
                    (4, 1, 0),
                    (6, 1, 0),
                    (7, 1, 0),
                    (8, 1, 0),
                    (9, 1, 0xff),
                    (10, 1, 0xff),
                    (101, 2, 0),
                    (102, 14, 0),
                    (103, 2, 0),
                    (108, 1, 0),
                ] {
                    world.arrays.insert(id, bare(stride, fill));
                }
                world.size = requested;
                world.rebuild_rooms()?;
                world.globals[27] = 0;
                load.created = interpreter.reconcile_controllers(&mut world)?.created.len();
            } else {
                load.created = interpreter.resize(&mut world)?.created.len();
            }
            world.clear_family()?;
            load.queued = world.removals.len();
            load.removed = interpreter.clear(&mut world)?.len();
            world.arrays.clear();
            // 6a and 6b: the lot arrays, then the saved floor and wall IDs.
            let version = file
                .version()
                .ok_or("the house file has no HOUS 1 chunk, which holds its version")?;
            world.read_arrays(&file.arrays, version)?;
            surfaces = surfaces_res?;
            load.renumbered = world.renumber_surfaces(
                file.floor_map.as_deref(),
                file.wall_map.as_deref(),
                &surfaces,
            )?;
            // 6c and 7: the type table, which marks the types whose scripts
            // changed. Its GUIDs have been through the house's GUID table
            // (0x43a6fb, in `House::load`).
            let types = &file.types.entries;
            for entry in types {
                let object = catalog
                    .object(entry.guid)
                    .ok_or_else(|| format!("type {} has no definition", entry.id))?;
                if interpreter.type_changed(entry) == Some(true) {
                    let current = [Callback::Init, Callback::Main]
                        .map(|c| program.signature(object.resource, program.callback(object, c)));
                    load.mismatches.push(format!(
                        "  type {} {:?} (0x{:08X}): saved {:08x}/{:08x}, linked {:08x}/{:08x}",
                        entry.id,
                        entry.name,
                        entry.guid,
                        entry.init_signature,
                        entry.main_signature,
                        current[0],
                        current[1]
                    ));
                }
            }
            load.types = types.len();
            load.changed = interpreter.read_types(&mut world, &file.types)?.len();
            if load.changed != load.mismatches.len() {
                return Err("the type table read and its listing disagree".into());
            }
            // 6d: the second clear, then 6e: the saved objects.
            load.cleared_again = interpreter.clear(&mut world)?.len();
            // Reuse `program.people` directly instead of rebuilding
            // AvatarRegistry a second time: `People::load_each` resolves
            // skeletons immutably via `AvatarRegistry::export_skeletons`, so
            // checking `unresolved_people` over `saved_guids` matches
            // `People::load` over the saved objects' GUIDs identically.
            let saved_guids: BTreeSet<u32> =
                file.objects.instances.values().map(|o| o.guid).collect();
            for &guid in &saved_guids {
                if let Some(reason) = unresolved_people.get(&guid) {
                    return Err(sims_content::Error::Unsupported(reason.clone()).into());
                }
            }
            let read = interpreter.read_objects_with_frame_tree_bits(
                &mut world,
                &file.objects,
                &program.people,
                frame_tree_bits,
            )?;
            load.read = read.objects.len();
            load.draws = read.draws;
            // 8: the lot-wide controllers, now among the saved objects. 9:
            // the ground level's object grid.
            let reconciled = interpreter.reconcile_controllers(&mut world)?;
            load.reconciled_created = reconciled.created.len();
            load.reconciled_removed = reconciled.removed.len();
            load.repaired = world.repair_grid()?.len();
            world.finish_object_read();
            load.queued_again = world.removals.len();
            // The original now works out the lot's rooms from the walls it
            // has read. That makes it give every object its room and ask
            // each object's function 7 (step 10), and then count the
            // rooms, which sets the lot's indoor area (step 10a). The count
            // changes every room's light, so the rooms are marked again.
            // The end of the house read marks them all once more (signal
            // 0xdd) and counts whatever waits.
            world.rebuild_rooms()?;
            let roomed = interpreter.assign_rooms(&mut world)?;
            load.moved = roomed.moved.len();
            load.asked = roomed.asked.len();
            interpreter.update_rooms(&mut world, 0)?;
            world.mark_all_rooms();
            interpreter.update_pending_rooms(&mut world)?;
            // 11: the removal queue is emptied. 12: the household that
            // lives in the house is selected.
            load.dropped = world.discard_removals().len();
            let number = neighborhood
                .houses()?
                .into_iter()
                .find(|(_, path)| path.file_name() == house.file_name())
                .map(|(number, _)| number)
                .ok_or("the house file's name does not give a house number")?;
            let occupied = neighborhood
                .family_in(number)
                .filter(|&(id, _)| !removed_families.contains(&i32::from(id)));
            let (family, budget, flags, members, magic_history) = match occupied {
                Some((family, record)) => (
                    family,
                    record.budget,
                    record.flags,
                    record.members.as_slice(),
                    record.magic_history()?,
                ),
                None => (0u16, 0i32, 0u32, &[][..], None),
            };
            load.family = family;
            load.house = number;
            // 0x42821a: the people who are not visitors, noted before the
            // family is selected.
            let residents = world.residents();
            world.select_family(
                i16::try_from(family)?,
                i16::try_from(number)?,
                budget,
                magic_history,
            )?;
            // 13: every object is visited in registration order. The step
            // stops at the first visit that is not ported, with the lot as
            // the visit before it left it.
            load.to_visit = world.order.len();
            let visited = interpreter.visit_objects(&mut world, &program.people);
            load.visited = visited.objects.len();
            load.reset = visited.reset.len();
            load.stopped = visited.stopped.map(|fault| fault.to_string());
            // 14: the indicators are created if no visit made them. 15: the
            // end of the household selection, which works out again who is
            // a visitor (`World::finish_selection`). 16: the
            // loaded house is announced, which asks for the indicators once
            // more and clears the selected Sim. 17 and 18: the funds are set
            // again and the family's first member is selected. 19: the game
            // enters the lot's panel mode. 20 changes nothing here. 21 and
            // 22: the waiting rooms are counted and the interface's wait check
            // clears global 12.
            if load.stopped.is_none() {
                let made = interpreter.ensure_indicators(&mut world)?.is_some();
                world.finish_selection(&Household {
                    house: i32::try_from(number)?,
                    flags,
                    members,
                    characters: &program.characters,
                    residents: &residents,
                    zoning: &program.zoning,
                })?;
                let edit = crate::lifecycle::apply_vacant_zoned_load(&interpreter, &mut world)?;
                let made_again = interpreter.announce_house(&mut world)?.is_some();
                let sim = interpreter.select_resident(&mut world, budget, members)?;
                if edit {
                    // 0x4f2520 -> 0x4ce44f: the shared tail opens the Buy panel.
                    interpreter.set_mode(&mut world, PanelMode::Buy)?;
                } else {
                    interpreter.go_live(&mut world)?;
                }
                let counted = interpreter.before_frame(&mut world)?.len();
                load.finished = Some(Finished {
                    indicators_made: made || made_again,
                    sim,
                    counted,
                });
            }
        }
        let saved = &file.objects.instances;
        load.saved_objects = saved.len();
        load.saved_people = saved.values().filter(|o| o.person.is_some()).count();
        load.saved_ticks = file.simulator.ticks;
        load.libraries = program.libraries.len();
        let start = world.ticks;
        let loaded = world.hash();
        let zoning = if load.house == 0 {
            Some(1)
        } else {
            i16::try_from(load.house)
                .ok()
                .and_then(|id| program.zoning.get(&id).copied())
        };
        let (lot_name, lot_description) = read_lot_info(house, load.house, zoning);
        let fast = crate::program::ProgramFast::build(&program, &catalog);
        let architecture_prices = crate::lifecycle::LotPrices::load(install, &surfaces);
        Ok(Self {
            program,
            removed: Vec::new(),
            auto_save_requested: false,
            fast,
            catalog,
            surfaces,
            architecture_prices,
            world,
            tuning: None,
            player: Answers::choices(answers),
            frames,
            ticks: 0,
            start,
            load,
            halted: false,
            play: Play::default(),
            asks: false,
            answered: false,
            answered_emergency: false,
            asking: None,
            asking_special_panel: None,
            special_panels: crate::SpecialPanels::default(),
            special_panel_responses: std::collections::VecDeque::new(),

            view_rotation,
            floor_rotation: view_rotation,
            view_centre,
            replay_view: None,
            last_dialog_text: String::new(),
            character_names: BTreeMap::new(),
            default_character_name,
            lot_name,
            lot_description,
            loaded,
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
        })
    }

    /// Runs the next tick: the lot update, then the house view's frame if
    /// one is drawn after it. The first step first draws the frame before
    /// the first tick, if one is drawn there.
    ///
    /// After a step fails in its tick or a frame, every later step fails
    /// with [`StepError::Halted`] and changes nothing. A step that fails
    /// before it starts ([`StepError::Incomplete`], [`StepError::Tuning`])
    /// changes nothing either.
    ///
    /// The update's [`Update::sounds`] holds the requests to the sound
    /// system the step made, the frames' included ([`crate::sounds`]).
    pub fn step(&mut self) -> Result<Update, StepError> {
        self.step_in(false)
    }

    /// Runs the next tick in play mode ([`crate::play`]): an error in an
    /// object's tick, such as an unported primitive, resets the object as
    /// the original does on a SimAntics error, and the lot goes on. Faults
    /// during end-of-update removals, resident reselection, and midnight
    /// daily rollover are caught in [`Update::errors`] and cleaned up safely
    /// (force-removing faulting queued objects without dangling references)
    /// rather than halting the lot. A frame that fails is skipped and noted
    /// in [`Update::frame_errors`]. Missing required globals or unanswered
    /// dialogs still stop the step as in [`Lot::step`].
    ///
    /// Play mode is not the original's behaviour wherever a caught error
    /// comes from something not ported, so a lot stepped this way is not
    /// one to compare with the original. [`Lot::step`] is unchanged by it.
    pub fn step_play(&mut self) -> Result<Update, StepError> {
        self.step_in(true)
    }

    pub(crate) fn step_in(&mut self, play: bool) -> Result<Update, StepError> {
        if self.halted {
            return Err(StepError::Halted);
        }
        if self.load.finished.is_none() {
            return Err(StepError::Incomplete);
        }
        if self.tuning.is_none() {
            let tuning = self
                .program
                .motive_tuning()
                .map_err(|error| StepError::Tuning(error.to_string()))?;
            self.tuning = Some(tuning);
        }
        if !self.asks {
            // A lot restored from a save made once a dialog was answered
            // takes input again after this step, as the saved lot would.
            self.answered = false;
            self.answered_emergency = false;
            let result = self.advance(play, None).map_err(Stop::into_step);
            self.replay_view = None;
            if result.is_err() {
                self.halted = true;
            } else {
                self.apply_deferred_offline_sync();
            }
            self.sync_active_buy_cursor();
            return result;
        }
        if self.asking.is_some() || self.asking_special_panel.is_some() {
            return Err(StepError::Asking {
                tick: self.ticks + 1,
            });
        }
        // The tick may stop at a dialog the player has not answered; it
        // then runs again from here once they have, using the original
        // camera view (`replay_view`) even if the player moved the camera
        // while the dialog was showing. The objects of the snapshot it goes
        // back to are kept in a `Rollback` the scheduler can reach.
        let mut world = self.world.clone();
        let rollback = (!full_clone_rollback()).then(|| RefCell::new(Rollback::take(&mut world)));
        let before = (
            world,
            self.play.clone(),
            self.ticks,
            self.player.clone(),
            self.special_panels.clone(),
            self.special_panel_responses.clone(),
            self.answered_emergency,
            self.coop.clone(),
        );
        self.answered = false;
        self.answered_emergency = false;
        let result = self.advance(play, rollback.as_ref());
        let go_back = |lot: &mut Self| {
            let (
                mut world,
                play,
                ticks,
                player,
                special_panels,
                special_panel_responses,
                answered_emergency,
                coop,
            ) = before;
            if let Some(rollback) = rollback {
                rollback.into_inner().restore(&mut world);
            }
            let partway = std::mem::replace(&mut lot.world, world);
            lot.play = play;
            lot.ticks = ticks;
            lot.player = player;
            lot.special_panels = special_panels;
            lot.special_panel_responses = special_panel_responses;
            lot.answered_emergency = answered_emergency;
            lot.coop = coop;
            lot.replay_view
                .get_or_insert((lot.view_rotation, lot.view_centre));
            partway
        };
        match result {
            Err(Stop::Asks {
                tick,
                shown,
                character_names,
            }) => {
                let partway = go_back(self);
                self.asking = Some(Box::new(Asking {
                    shown,
                    world: partway,
                    character_names,
                }));
                Err(StepError::Asking { tick })
            }
            Err(Stop::AsksSpecialPanel { tick, shown }) => {
                let partway = go_back(self);
                self.asking_special_panel = Some(Box::new(AskingSpecialPanel {
                    shown,
                    world: partway,
                }));
                Err(StepError::Asking { tick })
            }
            result => {
                self.replay_view = None;
                let result = result.map_err(Stop::into_step);
                if result.is_err() {
                    self.halted = true;
                } else {
                    self.apply_deferred_offline_sync();
                }
                self.sync_active_buy_cursor();
                result
            }
        }
    }

    /// The tick and its frames, for a lot that can step. An interactive
    /// tick's `rollback` holds the objects it would go back to.
    fn advance(
        &mut self,
        play: bool,
        rollback: Option<&RefCell<Rollback>>,
    ) -> Result<Update, Stop> {
        let coop_cell = self.coop.take().map(RefCell::new);
        let result = self.advance_with_coop(play, coop_cell.as_ref(), rollback);
        self.coop = coop_cell.map(RefCell::into_inner);
        result
    }

    /// Inner tick execution with an optional co-op context cell so `self.coop`
    /// is unconditionally restored on every exit path (including `Stop::Asks`
    /// and errors).
    fn advance_with_coop(
        &mut self,
        play: bool,
        coop: Option<&RefCell<crate::coop::CoopVmContext>>,
        rollback: Option<&RefCell<Rollback>>,
    ) -> Result<Update, Stop> {
        let tuning = self.tuning.as_ref().ok_or(StepError::Incomplete)?;
        let asks = self.asks;
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let masks_rebuilt = Cell::new(0);
        let dialog_text = RefCell::new(self.last_dialog_text.clone());
        let character_names = RefCell::new(self.character_names.clone());
        let special_panels = RefCell::new(self.special_panels.clone());
        let (view_rotation, view_centre) = if let Some(coop_cell) = coop {
            // In co-op mode, local camera panning (`self.view_centre`) is UI-only
            // and never feeds the shared simulation (`docs/vision.md`); portrait
            // search reads the authoritative lot-coordinate `portrait_anchor`
            // from `CoopVmContext`, and base rotation comes from the host's
            // stamped rotation in `CoopVmContext`.
            (coop_cell.borrow().host_camera_rotation(), None)
        } else {
            self.replay_view
                .unwrap_or((self.view_rotation, self.view_centre))
        };
        // When `world.families` holds family 0, leave `active_family` as `None`
        // so `family_zero_members` reads `world.families` live across any
        // mid-tick routine 4/6 mutations; supply an empty slice only on
        // unoccupied lots with no family 0 record.
        let active_family = (self.load.house != 0
            && self.load.family == 0
            && !self.world.families.iter().any(|f| f.id == 0))
        .then_some(&[][..]);
        let interpreter = Interpreter {
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            masks_rebuilt: Some(&masks_rebuilt),
            view_rotation,
            view_centre,
            dialog_text: Some(&dialog_text),
            character_names: Some(&character_names),
            default_character_name: Some(&self.default_character_name),
            architecture_prices: Some(&self.architecture_prices),
            active_family,
            coop,
            special_panels: Some(&special_panels),
            rollback,
            nonzero_low_pointer_checks: (coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut frame_errors = Vec::new();
        let mode = crate::panel_mode(&self.world);
        if self.ticks == 0
            && self.frames.after(0)
            && let Err(error) = interpreter.draw_frame_in(&mut self.world, VIEW_LEVEL, mode)
        {
            if !play {
                return Err(StepError::Frame {
                    tick: 0,
                    error: error.to_string(),
                    update: None,
                }
                .into());
            }
            frame_errors.push(SkippedFrame {
                after: 0,
                error: error.to_string(),
            });
        }
        let tick = self.ticks + 1;
        // The idle loop sets a speed of its own before it runs the update
        // (0x46d9d6, `World::idle_speed`).
        let residential = residential(&self.world, &self.program);
        self.world.idle_speed(residential);
        // The application's poll (0x4d1a8b → 0x4764fe) before the next
        // update sees 0 once the clicked dialog's button is destroyed.
        // The poll runs once per pass of the application's loop, whose
        // idle call can run several updates (0x46da70 to 0x46dac7); here
        // every update is taken to follow a poll (unverified). Inside such
        // a batch, the original would still show a clicked bitmap.
        if let Err(error) = publish_waited_for(&mut self.world, 0) {
            return Err(StepError::Tick {
                tick,
                start: self.start.wrapping_add(self.ticks),
                error: TickError::from(error).to_string(),
                update: None,
            }
            .into());
        }
        let mut lot_player = LotPlayer {
            answers: &mut self.player,
            special_panels: &mut self.special_panel_responses,
            wait_for_books: asks,
        };
        let (update, result) = interpreter.lot_update_kept(
            &mut self.world,
            tuning,
            &mut lot_player,
            play.then_some(&mut self.play),
        );
        let mut update = Update {
            frame_errors,
            ..update
        };
        if let Err(error) = result {
            return Err(match error {
                // Nobody has answered: the player is asked.
                TickError::Unanswered { shown, given: None } if asks => Stop::Asks {
                    tick,
                    shown,
                    character_names: character_names.into_inner(),
                },
                TickError::UnansweredSpecialPanel { shown, given: None } if asks => {
                    Stop::AsksSpecialPanel { tick, shown }
                }
                error => {
                    // In play mode what came before the failure goes with
                    // it: the errors caught, a skipped first frame, and
                    // the sounds.
                    update.sounds = sounds.take();
                    update.ui_effects = ui_effects.take();
                    update.masks_rebuilt = masks_rebuilt.get();
                    StepError::Tick {
                        tick,
                        start: self.start.wrapping_add(self.ticks),
                        error: error.to_string(),
                        update: play.then(|| Box::new(update)),
                    }
                    .into()
                }
            });
        }
        self.ticks = tick;
        // After each update (0x46da70) the idle call looks at global 11,
        // which Special Effect sets (0x44aad6): when it is set, the call
        // clears it and returns (0x46da98, 0x46dacc), leaving the rest of
        // its time to the next idle call, which sets the idle speed again
        // (changing nothing more) before its first update. The call
        // returns without clearing it when 0x6e54a8 is set, or when the
        // simulator's byte +0xd4 is set and a message is waiting (0x46da75,
        // 0x46da86); neither is taken to happen here (unverified). Whether the message loop draws in between is
        // the draw timer's to say, which the input schedule's frames stand
        // for, so no draw is added (unverified). See
        // docs/decisions/20261115-snap-offset-order.md.
        let effect_shown = self
            .world
            .globals
            .get_mut(EFFECT_SHOWN)
            .is_some_and(|effect| std::mem::replace(effect, 0) != 0);
        // Otherwise the idle call serves the simulator's neighborhood
        // requests (0x46daa0, [`crate::neighborhood_requests`]); one that
        // succeeds sets the auto-save request (0x46dc55) the idle call then
        // drains (0x46daa5, [`Lot::take_auto_save_requested`]). In play
        // mode a request the port cannot serve fails instead of halting
        // the lot, and its trap is noted in [`Update::errors`].
        if !effect_shown {
            let mut caught = Vec::new();
            let served = crate::neighborhood_requests::serve(&mut self.world, |world, request| {
                match crate::neighborhood_requests::native_service(world, request) {
                    Err(trap) if play => {
                        caught.push((request.object, trap));
                        Ok(false)
                    }
                    result => result,
                }
            });
            match served {
                Ok(succeeded) => {
                    if succeeded {
                        self.auto_save_requested = true;
                    }
                }
                Err(trap) => {
                    return Err(StepError::Tick {
                        tick,
                        start: self.start.wrapping_add(tick - 1),
                        error: TickError::from(crate::fault::Fault {
                            object: 0,
                            at: None,
                            trap,
                        })
                        .to_string(),
                        update: None,
                    }
                    .into());
                }
            }
            update
                .errors
                .extend(
                    caught
                        .into_iter()
                        .map(|(object, trap)| crate::play::ScriptError {
                            tick,
                            object,
                            fault: crate::fault::Fault {
                                object,
                                at: None,
                                trap,
                            },
                            in_thread: false,
                            then: None,
                            recovery: crate::play::Recovery::Reset,
                        }),
                );
        }
        if self.deferred_joiners.is_some()
            && let Err(error) = crate::travel::reconcile_deferred_joiners(
                &interpreter,
                &mut self.world,
                &mut self.deferred_joiners,
            )
            && !play
        {
            return Err(StepError::Tick {
                tick,
                start: self.start.wrapping_add(tick - 1),
                error: TickError::from(error).to_string(),
                update: None,
            }
            .into());
        }
        // Between lot updates the game handles its messages, which
        // redraws the family panel.
        interpreter.refresh_family_panel(&mut self.world);
        let frame = if self.frames.after(tick) {
            let mode = crate::panel_mode(&self.world);
            interpreter
                .draw_frame_in(&mut self.world, VIEW_LEVEL, mode)
                .err()
        } else {
            None
        };
        // The step's sounds go with its update whether or not the frame
        // failed.
        update.sounds = sounds.into_inner();
        update.ui_effects = ui_effects.into_inner();
        update.masks_rebuilt = masks_rebuilt.get();
        self.last_dialog_text = dialog_text.into_inner();
        self.character_names = character_names.into_inner();
        self.special_panels = special_panels.into_inner();
        if let Some(error) = frame {
            if play {
                update.frame_errors.push(SkippedFrame {
                    after: tick,
                    error: error.to_string(),
                });
                return Ok(update);
            }
            return Err(StepError::Frame {
                tick,
                error: error.to_string(),
                update: Some(Box::new(update)),
            }
            .into());
        }
        Ok(update)
    }

    /// Queues on `person` the interaction of `object` with menu number
    /// `menu`, as picking it from the pie menu does ([`crate::orders`]).
    /// Returns the action's number, or None when the person's queue took
    /// nothing. Call it between steps, as the original takes the player's
    /// input between lot updates.
    ///
    /// An order that fails changes nothing, and does not halt the lot. One
    /// the full queue does not take still changes it: the action took its
    /// number before the queue was checked (0x45d30d, before 0x45d4c8's
    /// count), as in the original.
    pub fn queue_interaction(
        &mut self,
        person: u16,
        object: u16,
        menu: u32,
    ) -> Result<Option<i32>, OrderError> {
        self.ready()?;
        let character_names = RefCell::new(self.character_names.clone());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            character_names: Some(&character_names),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let queued = interpreter
            .order(&mut world, person, object, menu)
            .map_err(OrderError::Refused)?;
        self.world = world;
        Ok(queued)
    }

    /// Lists the pie menu `person` is offered on `object`
    /// ([`Interpreter::pie_menu`]). Call it between steps, at the moments
    /// the original lists it: when the cursor first reaches an object
    /// (0x48c834), not on the click. Listing runs the entries' check trees,
    /// which change the lot as the original's do, so a recording of play
    /// must note each call.
    ///
    /// A listing that fails on something not ported changes nothing (the
    /// original has no such failure), and does not halt the lot.
    pub fn pie_menu(&mut self, person: u16, object: u16) -> Result<Menu, OrderError> {
        self.ready()?;
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            character_names: Some(&character_names),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let entries = interpreter
            .pie_menu(&mut world, person, object)
            .map_err(OrderError::Refused)?;
        self.world = world;
        Ok(Menu {
            entries,
            sounds: sounds.into_inner(),
        })
    }

    /// Checks again the action of the pie menu's entry the pointer has
    /// reached ([`Interpreter::highlight`], 0x48df28). Call it between
    /// steps when the pointer reaches an entry of an open menu: the check
    /// tree changes the lot, so a recording of play must note each call.
    /// Returns the action as the check left it, and the requests to the
    /// sound system its tree made. A check that fails on something not
    /// ported changes nothing, as for [`Lot::pie_menu`].
    pub fn highlight(
        &mut self,
        person: u16,
        action: sims_formats::saved_objects::Interaction,
    ) -> Result<Highlight, OrderError> {
        self.ready()?;
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            character_names: Some(&character_names),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let action = interpreter
            .highlight(&mut world, person, action)
            .map_err(OrderError::Refused)?;
        self.world = world;
        Ok(Highlight {
            action,
            sounds: sounds.into_inner(),
        })
    }

    /// Queues the action of an entry [`Lot::pie_menu`] listed for
    /// `person` on the action's caller, as picking it does
    /// ([`Interpreter::pick`]): `person`, but for the offer to join
    /// `person`'s running interaction, which is queued on the person the
    /// menu was listed on. Returns the action's number, or None when the
    /// queue took nothing (it is full, the action's entry is gone, or the
    /// action has no caller). An order that fails changes nothing, as for
    /// [`Lot::queue_interaction`].
    pub fn pick(
        &mut self,
        person: u16,
        action: sims_formats::saved_objects::Interaction,
    ) -> Result<Option<i32>, OrderError> {
        self.ready()?;
        let character_names = RefCell::new(self.character_names.clone());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            character_names: Some(&character_names),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let queued = interpreter
            .pick(&mut world, person, action)
            .map_err(OrderError::Refused)?;
        self.world = world;
        Ok(queued)
    }

    /// Cancels `person`'s action numbered `uid`, as a press on its icon
    /// in the queue does ([`Interpreter::cancel`], 0x45d5f8), between
    /// steps. Returns whether the press counts (the original then plays
    /// `UI_queue_delete`, else `UI_error`), and the requests to the sound
    /// system the trees it ran made. A cancel that fails changes nothing,
    /// as for [`Lot::queue_interaction`].
    pub fn cancel(&mut self, person: u16, uid: i32) -> Result<Cancelled, OrderError> {
        self.ready()?;
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            character_names: Some(&character_names),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let counts = interpreter
            .cancel(&mut world, person, uid)
            .map_err(OrderError::Refused)?;
        self.world = world;
        Ok(Cancelled {
            counts,
            sounds: sounds.into_inner(),
        })
    }

    /// Runs the event owner's `"show situation info"` named tree synchronously
    /// on the owner's thread (`cTutorialIcon::OnMouseDownL` `0x4ffefa` ->
    /// `0x444c73` -> `0x452bed` -> `0x4021f2` / `0x4749b5`), with `stack_object
    /// = 0` and empty arguments.
    ///
    /// Returns `EventIconTrigger { ran: false, .. }` silently when there is no
    /// event owner (`World::event_owner == 0`), the owner is missing, or the
    /// owner has no `"show situation info"` tree (`0x452c29` -> `0x452c3e`).
    /// On a fault (including native error `0x44f` if the tree attempts to
    /// yield), leaves the lot unchanged and does not halt it.
    pub fn trigger_event_owner_icon(&mut self) -> Result<EventIconTrigger, OrderError> {
        self.ready()?;
        let owner = self.world.event_owner;
        if owner == 0 {
            return Ok(EventIconTrigger::default());
        }
        let Some(owner_obj) = self.world.objects.get(&owner) else {
            return Ok(EventIconTrigger::default());
        };
        let Some(def) =
            crate::interpreter::object_definition(&self.catalog, &self.world, owner_obj.guid)
        else {
            return Ok(EventIconTrigger::default());
        };
        let tree = match self
            .program
            .named_tree(def.resource, SHOW_SITUATION_INFO_TREE)
        {
            Ok(Some(tree)) => tree,
            Ok(None) => return Ok(EventIconTrigger::default()),
            Err(message) => {
                return Err(OrderError::Refused(crate::Fault {
                    object: owner,
                    at: None,
                    trap: crate::Trap::unsupported(message),
                }));
            }
        };
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let masks_rebuilt = Cell::new(0u8);
        let character_names = RefCell::new(self.character_names.clone());
        let dialog_text = RefCell::new(self.last_dialog_text.clone());
        let special_panels = RefCell::new(self.special_panels.clone());
        let active_family = (self.load.house != 0
            && self.load.family == 0
            && !self.world.families.iter().any(|f| f.id == 0))
        .then_some(&[][..]);
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            masks_rebuilt: Some(&masks_rebuilt),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            character_names: Some(&character_names),
            default_character_name: Some(&self.default_character_name),
            active_family,
            dialog_text: Some(&dialog_text),
            special_panels: Some(&special_panels),
            architecture_prices: Some(&self.architecture_prices),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let prev_dialogs = world.dialogs.records.len();
        interpreter
            .run_tree(&mut world, owner, tree, 0, &[], crate::TURN_BUDGET)
            .map_err(OrderError::Refused)?;
        let panels = special_panels.into_inner();
        let mut non_modal_shown = Vec::new();
        if panels.present_non_modal {
            for record in &mut world.dialogs.records[prev_dialogs..] {
                let kind = record.operands[5] & 0x7f;
                if record.status == 0
                    && !crate::primitives::dialog::modal(&record.operands)
                    && kind <= 4
                {
                    record.status = 1; // SHOWN
                    non_modal_shown.push(record.caller);
                }
            }
        }
        self.world = world;
        self.character_names = character_names.into_inner();
        self.last_dialog_text = dialog_text.into_inner();
        self.special_panels = panels;
        Ok(EventIconTrigger {
            ran: true,
            sounds: sounds.into_inner(),
            ui_effects: ui_effects.into_inner(),
            masks_rebuilt: masks_rebuilt.get(),
            non_modal_shown,
        })
    }

    /// Selects the Sim `person` as the player does from a portrait,
    /// between steps ([`Interpreter::select`], 0x445449): the Sim
    /// selected before is deselected, and the indicators move. Returns
    /// the requests to the sound system the indicators' trees made.
    ///
    /// Deselecting refreshes the deselected Sim's animator at the lot's
    /// tick count (0x58da12 with 0), which can move its head and person
    /// words 42 and 45.
    ///
    /// A selection that fails changes nothing, as for
    /// [`Lot::queue_interaction`]. Only a person can be selected; which
    /// people the interface lets the player select (the portraits of the
    /// household) is the caller's to decide.
    pub fn select(&mut self, person: u16) -> Result<Vec<crate::SoundEvent>, OrderError> {
        self.ready()?;
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        interpreter
            .select(&mut world, Some(person))
            .map_err(OrderError::Refused)?;
        // Selection triggers a control-panel redraw (0x53a01f -> 0x4cfcdb),
        // refreshing the selected Sim's family-friends cache on non-residential
        // lots (and global 9's family on residential lots).
        interpreter.refresh_family_panel(&mut world);
        self.world = world;
        Ok(sounds.into_inner())
    }

    /// Refreshes the animator of the person `person` between steps, at the
    /// lot's tick count, as the original's interface does with 0x58da12
    /// and 0 (deselecting a Sim, putting an interface marker in its head;
    /// [`Interpreter::refresh_animator`]). The refresh can end a clip a
    /// step early and so move the person's next script a tick earlier,
    /// which changes the lot.
    ///
    /// This is for a host replaying a recording of the original that made
    /// such a refresh from interface code not ported (Scenario 4's
    /// seg4a, docs/decisions/20261129-scenario4-goth-night-parity.md); a
    /// host of its own play has no use for it. A refresh that fails
    /// changes nothing, as for [`Lot::queue_interaction`]. The sounds the
    /// refresh's clip events play are returned, as [`Lot::select`]'s are.
    pub fn refresh_animator(&mut self, person: u16) -> Result<Vec<crate::SoundEvent>, OrderError> {
        self.ready()?;
        if self
            .world
            .objects
            .get(&person)
            .is_none_or(|object| object.person.is_none())
        {
            return Err(OrderError::Refused(crate::Fault {
                object: person,
                at: None,
                trap: crate::fault::Trap::invalid(format!(
                    "object {person} is not a person on the lot"
                )),
            }));
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        interpreter
            .refresh_animator(&mut world, person)
            .map_err(|trap| {
                OrderError::Refused(crate::Fault {
                    object: person,
                    at: None,
                    trap,
                })
            })?;
        self.world = world;
        Ok(sounds.into_inner())
    }

    /// Refreshes every visible person's animator at the lot's tick count for
    /// `level` (`0x4b1bda` -> `0x58da12(0)`), as the house view does when Live
    /// Mode pauses (`0x4cee7f`) or rotates (`0x4a7f9b`).
    pub fn refresh_visible_people_at_level(
        &mut self,
        level: i8,
    ) -> Result<PeopleRefresh, OrderError> {
        self.ready()?;
        if self.coop.is_some() {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(
                    "cannot invoke local refresh_visible_people while co-op session is attached"
                        .into(),
                ),
            }));
        }
        let size = i32::from(self.world.size);
        let has_visible = self.world.people.iter().any(|&id| {
            let Some(object) = self.world.objects.get(&id) else {
                return false;
            };
            let Some(person) = object.person.as_ref() else {
                return false;
            };
            let [x, y, z] = World::tile(object.position);
            let inside =
                (1..size - 1).contains(&i32::from(x)) && (1..size - 1).contains(&i32::from(y));
            let upper = person.data.get(40).copied().unwrap_or(0) != 0;
            (z <= level && inside) || (i32::from(z) == i32::from(level) + 1 && upper)
        });
        if !has_visible {
            return Ok(PeopleRefresh::default());
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (!self.nonzero_low_pointer_checks.is_empty())
                .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let refreshed = interpreter
            .refresh_visible_people(&mut world, level)
            .map_err(|(object, trap)| {
                OrderError::Refused(crate::Fault {
                    object,
                    at: None,
                    trap,
                })
            })?;
        self.world = world;
        Ok(PeopleRefresh {
            refreshed,
            sounds: sounds.into_inner(),
        })
    }

    /// Sets the idle loop's own speed between ticks (`0x46d9d6`,
    /// [`World::idle_speed`]), as the original's idle loop does on each
    /// pass, whether an update is due or not and paused or not. Each step
    /// does it too, before its update, so a host that only steps gets the
    /// same ticks; a host with a clock calls this on each pass of its own,
    /// so that a speed set between ticks meets the idle loop's as the
    /// original's does. Returns whether it called the setter, which
    /// restarts the original's clocks, even when the speed stays the same.
    pub fn idle_speed(&mut self) -> Result<bool, OrderError> {
        self.ready()?;
        let residential = residential(&self.world, &self.program);
        Ok(self.world.idle_speed(residential))
    }

    /// Sets the game's speed between ticks, as the panel's speed buttons
    /// do ([`sims_sim::speed`], `0x46d697`): globals 16 and 18. Returns
    /// the milliseconds the original waits between two lot updates at
    /// that speed; when to step is the caller's.
    pub fn set_speed(&mut self, speed: i32) -> Result<u32, OrderError> {
        self.ready()?;
        Ok(self.world.set_speed(speed))
    }

    /// Refreshes every visible person's animator at the lot's current tick on
    /// the default view level (`0x4b1bda`, `HouseView::RefreshAllPeople`), as
    /// `HouseView::SetRotation` (`0x4a7dfe` -> `0x4a7f9b`) and Live-mode
    /// `cSimUI::SetPaused(true)` (`0x4cee4a` -> `0x4cee7f`) do in `Sims.exe` 1.91.
    pub fn refresh_visible_people(&mut self) -> Result<(), OrderError> {
        self.refresh_visible_people_at_level(VIEW_LEVEL).map(|_| ())
    }

    /// Pauses the game between ticks (`0x46d813`): global 17 is set, and
    /// each step from now on is a partial pass in which the clock stands.
    /// The original goes on updating the lot while paused, so the caller
    /// should go on stepping it. Returns whether the game was running.
    ///
    /// Note: in `Sims.exe` 1.91, Live-mode `cSimUI::SetPaused(true)`
    /// (`0x4cee4a` -> `0x4cee7f`) also calls `HouseView::RefreshAllPeople`
    /// ([`Lot::refresh_visible_people`]); callers that want that exact refresh
    /// can invoke it explicitly (leaving `Lot::pause` pure so existing
    /// visual-ratchet baselines remain unchanged until re-pinned).
    pub fn pause(&mut self) -> Result<bool, OrderError> {
        self.ready()?;
        Ok(self.world.pause())
    }

    /// Runs the game again between ticks (`0x46d83a`): global 17 is
    /// cleared. Returns whether the game was paused.
    pub fn unpause(&mut self) -> Result<bool, OrderError> {
        self.ready()?;
        Ok(self.world.unpause())
    }

    /// Enables or disables the Buy Mode `move_objects` cheat override on this
    /// live lot (default `false`). When enabled, Buy Mode Hand tool pickup,
    /// placement, rotation, and deletion bypass normal occupancy/in-use/locked
    /// guards while still enforcing lot coordinate bounds and protecting
    /// persons, reserved sentinels, global controllers, and surface children.
    /// Does not affect normal simulation ticks.
    pub fn set_move_objects(&mut self, enabled: bool) {
        self.move_objects = enabled;
    }

    /// Whether the Buy Mode `move_objects` cheat override is currently enabled.
    pub fn move_objects(&self) -> bool {
        self.move_objects
    }

    /// Sets the Options panel's live picture-in-picture check box (options
    /// +4, `0x4cfe18`) this lot's scripts read (Special Effect, `0x44ab49`).
    /// It changes how long a Special Effect waits, so a co-op lot ignores it
    /// and runs with it on.
    pub fn set_live_pip(&mut self, enabled: bool) {
        self.live_pip = enabled;
    }

    /// The live picture-in-picture check box this lot was given.
    pub fn live_pip(&self) -> bool {
        self.live_pip
    }

    /// Adjusts household funds by signed `delta` directly on the live
    /// [`World`] without invoking [`Lot::restore`], preserving Buy/Build undo
    /// history and `neighborhood_origin`. Updates globals 13 and 14 via
    /// [`World::set_funds`] (respecting budget mode `global[32]`), clamps the
    /// resulting balance to the exact lossless `globals[13..14]` script range
    /// `[-327_689_999, 327_679_999]`, refuses mutation while a co-op session is
    /// attached, and returns the resulting `world.budget.funds`.
    pub fn add_funds(&mut self, delta: i32) -> Result<i32, OrderError> {
        const MIN_CHEAT_FUNDS: i32 = -327_689_999;
        const MAX_CHEAT_FUNDS: i32 = 327_679_999;
        self.ready()?;
        if self.coop.is_some() {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(
                    "cannot invoke local add_funds cheat while co-op session is attached".into(),
                ),
            }));
        }
        let next = self
            .world
            .budget
            .funds
            .saturating_add(delta)
            .clamp(MIN_CHEAT_FUNDS, MAX_CHEAT_FUNDS);
        self.world.set_funds(next).map_err(|error| {
            OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(error.to_string()),
            })
        })?;
        Ok(self.world.budget.funds)
    }

    /// Sets the live lot clock to `hour:00:00` (`0..24`) directly on the live
    /// [`World`] without invoking [`Lot::restore`], preserving Buy/Build undo
    /// history and `neighborhood_origin`. Updates global 0 (hour), clears
    /// globals 5 and 6 (minute/second), updates global 4 (time-of-day period,
    /// marking all rooms for light recount when the period changes, matching
    /// `0x46d86f` / `0x46d525`), and refuses mutation while a co-op session is
    /// attached.
    pub fn set_hour(&mut self, hour: u8) -> Result<(), OrderError> {
        self.ready()?;
        if self.coop.is_some() {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(
                    "cannot invoke local set_hour cheat while co-op session is attached".into(),
                ),
            }));
        }
        if hour >= 24 {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(format!("hour {hour} out of range 0..24")),
            }));
        }
        if self.world.globals.len() <= 6 {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(format!(
                    "lot has only {} globals; cannot set hour",
                    self.world.globals.len()
                )),
            }));
        }
        self.world.globals[0] = i16::from(hour);
        self.world.globals[5] = 0;
        self.world.globals[6] = 0;
        let tod = match hour {
            0..=5 => 2,
            6 => 3,
            7..=17 => 0,
            18 => 1,
            _ => 2,
        };
        if self.world.globals[4] != tod {
            self.world.globals[4] = tod;
            self.world.mark_all_rooms();
        }
        Ok(())
    }

    /// The simulation's active panel mode from global 19 (`0x4ce44f`).
    pub fn mode(&self) -> PanelMode {
        crate::panel_mode(&self.world)
    }

    /// Whether an emergency (`world.fires`, signal `0x108` / `iface+0x64`) is
    /// currently active on the committed lot or in a suspended mid-tick dialog
    /// snapshot (`asking` / `asking_special_panel`).
    pub fn has_active_emergency(&self) -> bool {
        !self.world.fires.is_empty()
            || (self.answered && self.answered_emergency)
            || self
                .asking
                .as_ref()
                .is_some_and(|a| !a.world.fires.is_empty())
            || self
                .asking_special_panel
                .as_ref()
                .is_some_and(|a| !a.world.fires.is_empty())
    }

    pub(crate) fn refuse_during_emergency(&self, action: &str) -> Result<(), OrderError> {
        if self.has_active_emergency() {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(format!(
                    "{action} is unavailable while an emergency is active"
                )),
            }));
        }
        Ok(())
    }

    /// Reconstructs `self.answered_emergency` after restoring a snapshot taken
    /// while an answered blocking dialog/panel tick was deferred before replay
    /// (`self.answered == true`). Walks every prompt stop reached by the saved
    /// answers/responses in execution order (checking `!world.fires.is_empty()`
    /// at each stop before post-prompt fire unregistrations run) and restores
    /// all mutable lot state verbatim.
    pub(crate) fn probe_answered_emergency(&mut self, play: bool) {
        if (!self.answered && self.replay_view.is_none())
            || !self.world.fires.is_empty()
            || self.load.finished.is_none()
            || self.halted
            || (self.player.len() == 0 && self.special_panel_responses.is_empty())
        {
            return;
        }
        if self.tuning.is_none() {
            let Ok(tuning) = self.program.motive_tuning() else {
                return;
            };
            self.tuning = Some(tuning);
        }
        let backup_world = self.world.clone();
        let backup_player = self.player.clone();
        let backup_ticks = self.ticks;
        let backup_start = self.start;
        let backup_halted = self.halted;
        let backup_play = self.play.clone();
        let backup_asks = self.asks;
        let backup_asking = self.asking.clone();
        let backup_asking_special_panel = self.asking_special_panel.clone();
        let backup_special_panels = self.special_panels.clone();
        let backup_special_panel_responses = self.special_panel_responses.clone();
        let backup_answered = self.answered;
        let backup_replay_view = self.replay_view;
        let backup_last_dialog_text = self.last_dialog_text.clone();
        let backup_character_names = self.character_names.clone();
        let backup_active_buy_cursor = self.active_buy_cursor.clone();
        let backup_coop = self.coop.clone();
        let backup_deferred_joiners = self.deferred_joiners.clone();
        let backup_removed = self.removed.clone();

        let restore_probe = |lot: &mut Self| {
            lot.world = backup_world.clone();
            lot.ticks = backup_ticks;
            lot.start = backup_start;
            lot.halted = backup_halted;
            lot.play = backup_play.clone();
            lot.asks = true;
            lot.asking = None;
            lot.asking_special_panel = None;
            lot.special_panels = backup_special_panels.clone();
            lot.answered = false;
            lot.answered_emergency = false;
            lot.replay_view = backup_replay_view;
            lot.last_dialog_text = backup_last_dialog_text.clone();
            lot.character_names = backup_character_names.clone();
            lot.active_buy_cursor = backup_active_buy_cursor.clone();
            lot.coop = backup_coop.clone();
            if let Some(ctx) = lot.coop.as_mut()
                && let Some(frozen) = ctx.frozen_dialog.clone()
            {
                ctx.session = frozen.session;
                ctx.activity_owners = frozen.activity_owners;
                if let Some(slot) = lot.world.globals.get_mut(crate::coop::GLOBAL_FREE_WILL) {
                    *slot = i16::from(frozen.free_will);
                }
            }
            lot.deferred_joiners = backup_deferred_joiners.clone();
            lot.removed.clear();
        };

        let max_dlg = backup_player.len();
        let max_sp = backup_special_panel_responses.len();
        let mut dlg_count = 0usize;
        let mut sp_count = 0usize;
        let emergency = loop {
            restore_probe(self);
            self.player = backup_player.prefix(dlg_count);
            self.special_panel_responses = backup_special_panel_responses
                .iter()
                .take(sp_count)
                .cloned()
                .collect();
            match self.advance(play, None) {
                Err(Stop::Asks { .. }) => {
                    if dlg_count >= max_dlg {
                        break false;
                    }
                    if !self.world.fires.is_empty() {
                        break true;
                    }
                    dlg_count += 1;
                }
                Err(Stop::AsksSpecialPanel { .. }) => {
                    if sp_count >= max_sp {
                        break false;
                    }
                    if !self.world.fires.is_empty() {
                        break true;
                    }
                    sp_count += 1;
                }
                _ => break false,
            }
        };

        self.world = backup_world;
        self.player = backup_player;
        self.ticks = backup_ticks;
        self.start = backup_start;
        self.halted = backup_halted;
        self.play = backup_play;
        self.asks = backup_asks;
        self.asking = backup_asking;
        self.asking_special_panel = backup_asking_special_panel;
        self.special_panels = backup_special_panels;
        self.special_panel_responses = backup_special_panel_responses;
        self.answered = backup_answered;
        self.replay_view = backup_replay_view;
        self.last_dialog_text = backup_last_dialog_text;
        self.character_names = backup_character_names;
        self.active_buy_cursor = backup_active_buy_cursor;
        self.coop = backup_coop;
        self.deferred_joiners = backup_deferred_joiners;
        self.removed = backup_removed;
        self.answered_emergency = emergency;
    }

    /// Switches the simulation's active panel mode between ticks
    /// (`0x4cea5d` + `0x4ce44f`). Leaving a non-Live mode back to
    /// [`PanelMode::Live`] marks all rooms uncounted, updates lot
    /// statistics, and clears global 19 (`0x416534`). Leaving any non-Live
    /// mode clears the Buy Mode Undo/Redo stacks and deletes any detached
    /// off-lot redo instances (`0x4cea5d` → `0x4933dc` → `0x48c20e`).
    pub fn set_mode(&mut self, mode: PanelMode) -> Result<(), OrderError> {
        self.set_mode_releasing_buy_cursor(mode, None)
    }

    /// Switches the simulation's active panel mode while tearing down an
    /// active Buy Mode `cursor` in exact native `0x4cea5d` order:
    /// 1. `0x4cea9e` → `0x416534` (`go_live` / `set_mode`),
    /// 2. `0x4ceac2` → `0x40726a` (`update_comeandsee`, while detached
    ///    history objects and the active Buy cursor/preview are still
    ///    registered so marker IDs and positions match native),
    /// 3. `0x4ceaf5` → `0x4933dc` → `0x48c20e` (`buy_purge_detached`,
    ///    keeping objects owned by `cursor` alive for step 4),
    /// 4. `0x4cec3a` → `0x4cef9b` → `0x487191` / `0x487105` (`buy_cancel` on
    ///    `cursor`, deleting unpaid previews or snapping back held existing
    ///    objects). If snapback is refused, the entire mode switch rolls back
    ///    atomically.
    pub fn set_mode_releasing_buy_cursor(
        &mut self,
        mode: PanelMode,
        cursor: Option<&BuyCursor>,
    ) -> Result<(), OrderError> {
        self.ready()?;
        if matches!(mode, PanelMode::Buy | PanelMode::Build) {
            self.refuse_during_emergency("Buy/Build mode")?;
        }
        let previous = self.mode();
        let clearing = previous != PanelMode::Live && mode != previous;
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let release_cursor = cursor
            .filter(|c| self.is_active_buy_cursor(c))
            .cloned()
            .or_else(|| {
                clearing
                    .then(|| self.active_buy_cursor.as_ref().map(|a| a.cursor.clone()))
                    .flatten()
            });
        let mut world = self.world.clone();
        interpreter
            .set_mode(&mut world, mode)
            .map_err(OrderError::Refused)?;
        if previous != PanelMode::Live && mode == PanelMode::Live {
            interpreter
                .update_comeandsee(&mut world)
                .map_err(OrderError::Refused)?;
        }
        if clearing {
            let mut keep = BTreeSet::new();
            if let Some(cur) = release_cursor.as_ref() {
                crate::buy::collect_cursor_ids(cur, &mut keep);
                keep.insert(interpreter.lead_object(&world, cur.cursor));
                keep.insert(interpreter.lead_object(&world, cur.held));
                // Protect any detached ancestor container holding `cur.held`
                // (e.g. an unpaid preview sitting in an undone table's slot)
                // until `buy_cancel` unlinks `cur.held` cleanly; a final pass
                // below purges any deferred off-lot container afterwards.
                let mut probe: Vec<u16> = keep.iter().copied().collect();
                while let Some(id) = probe.pop() {
                    if let Some(cid) = world
                        .objects
                        .get(&id)
                        .and_then(|o| o.data.get(2).copied())
                        .and_then(|c| u16::try_from(c).ok())
                        .filter(|&c| c != 0)
                    {
                        let lead = interpreter.lead_object(&world, cid);
                        if keep.insert(cid) {
                            probe.push(cid);
                        }
                        if keep.insert(lead) {
                            probe.push(lead);
                        }
                    }
                }
            }
            interpreter
                .buy_purge_detached(&mut world, &self.buy_redo, &keep)
                .map_err(OrderError::Refused)?;
            interpreter
                .buy_purge_detached(&mut world, &self.buy_undo, &keep)
                .map_err(OrderError::Refused)?;
            interpreter
                .buy_purge_detached(&mut world, &self.buy_orphans, &keep)
                .map_err(OrderError::Refused)?;
            let mut build_detached = Vec::new();
            for entry in self.build_undo.iter().chain(self.build_redo.iter()) {
                build_detached.extend_from_slice(entry.detached_objects());
            }
            interpreter
                .buy_purge_detached(&mut world, &build_detached, &keep)
                .map_err(OrderError::Refused)?;
        }
        if let Some(cur) = release_cursor.as_ref() {
            let live = self.strip_detached_origin_children(cur);
            interpreter
                .buy_cancel(&mut world, &live)
                .map_err(OrderError::Refused)?;
            if clearing {
                let empty = BTreeSet::new();
                interpreter
                    .buy_purge_detached(&mut world, &self.buy_redo, &empty)
                    .map_err(OrderError::Refused)?;
                interpreter
                    .buy_purge_detached(&mut world, &self.buy_undo, &empty)
                    .map_err(OrderError::Refused)?;
                interpreter
                    .buy_purge_detached(&mut world, &self.buy_orphans, &empty)
                    .map_err(OrderError::Refused)?;
                let mut build_detached = Vec::new();
                for entry in self.build_undo.iter().chain(self.build_redo.iter()) {
                    build_detached.extend_from_slice(entry.detached_objects());
                }
                interpreter
                    .buy_purge_detached(&mut world, &build_detached, &empty)
                    .map_err(OrderError::Refused)?;
            }
            self.active_buy_cursor = None;
        } else {
            let clear = self.reconcile_active_buy_cursor(&interpreter, &mut world, None);
            if clear {
                self.active_buy_cursor = None;
            }
        }
        if clearing && let Some(wall_cur) = self.active_wall_cursor.as_ref() {
            interpreter
                .build_cursor_close(&mut world, wall_cur)
                .map_err(OrderError::Refused)?;
        }
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        if clearing {
            self.buy_undo.clear();
            self.buy_redo.clear();
            self.buy_orphans.clear();
            self.build_undo.clear();
            self.build_redo.clear();
            self.undo_order.clear();
            self.redo_order.clear();
            self.active_wall_cursor = None;
        }
        Ok(())
    }

    /// Starts placing a newly purchased catalog object of catalog master GUID
    /// `guid` (`0x486f5a` → `0x421986` → `0x4215e6` → `0x4226bc`), wrapped
    /// in a `"Tile Cursor"` (`0x00000437`). Returns `Ok(None)` if the
    /// household cannot afford it.
    pub fn buy_start(
        &mut self,
        guid: u32,
        level: i32,
        direction: i16,
    ) -> Result<Option<BuyCursor>, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if self.active_buy_cursor.is_some() {
            return Ok(None);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut cursor = interpreter
            .buy_start(&mut world, guid, level, direction)
            .map_err(OrderError::Refused)?;
        if let Some(cur) = &mut cursor {
            let token = alloc_buy_cursor_token();
            cur.token = token;
            let cursor_lead = interpreter.lead_object(&world, cur.cursor);
            let held_lead = interpreter.lead_object(&world, cur.held);
            let mut owned_ids = BTreeSet::new();
            crate::buy::collect_cursor_ids(cur, &mut owned_ids);
            owned_ids.insert(held_lead);
            owned_ids.remove(&cur.cursor);
            owned_ids.remove(&cursor_lead);
            self.active_buy_cursor = Some(ActiveBuyCursor {
                token,
                cursor_lead,
                held_lead,
                existing: false,
                owned_ids,
                cursor: cur.clone(),
            });
        }
        self.world = world;
        Ok(cursor)
    }

    /// Whether existing lot object `id` (or its multi-tile group) can be
    /// picked up with the Buy Mode Hand Tool (`0x4352e8` / `0x422fdc`).
    pub fn can_pick_up(&self, id: u16) -> Result<bool, OrderError> {
        self.ready()?;
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            // The lockstep interpreter never has the cheat on.
            move_objects: self.coop.is_none() && self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        interpreter
            .can_pick_up(&self.world, id)
            .map_err(OrderError::Refused)
    }

    /// Whether existing lot object `id` (or its multi-tile group) can be sold
    /// or deleted in Buy Mode (`0x435440` / `0x423135`).
    pub fn can_delete(&self, id: u16) -> Result<bool, OrderError> {
        self.ready()?;
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.coop.is_none() && self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        interpreter
            .can_delete(&self.world, id)
            .map_err(OrderError::Refused)
    }

    /// Resale/depreciation value of `id` (`0x43219a`: lead `data[41]`, halved
    /// if any part has `data[15] != 0`).
    pub fn resale_value(&self, id: u16) -> Result<i32, OrderError> {
        self.ready()?;
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        interpreter
            .resale_value(&self.world, id)
            .map_err(OrderError::Refused)
    }

    /// The resale value of `id` ([`Self::resale_value`]) and how selling it
    /// from the Hand Tool refunds that value ([`crate::buy::SellRefund`],
    /// `0x487ae6`).
    pub fn sell_refund(&self, id: u16) -> Result<(i32, crate::buy::SellRefund), OrderError> {
        self.ready()?;
        let interpreter = Interpreter::new(&self.program, &self.catalog, Stream::Global);
        let value = interpreter
            .resale_value(&self.world, id)
            .map_err(OrderError::Refused)?;
        let mode = interpreter
            .sell_refund_mode(&self.world, id)
            .map_err(OrderError::Refused)?;
        Ok((value, mode))
    }

    /// The build-object list (`0x485870`) the catalog master of object `id`
    /// is in: its build type 1..=7, or `None` for an ordinary Buy object
    /// (`0x4878f3`'s tool state 2 when bought from the catalog).
    pub fn build_list(&self, id: u16) -> Result<Option<i16>, OrderError> {
        self.ready()?;
        Interpreter::new(&self.program, &self.catalog, Stream::Global)
            .build_list(&self.world, id)
            .map_err(OrderError::Refused)
    }

    /// Picks up an existing lot object with the Buy Mode Hand Tool
    /// (`0x485f98` → `0x486960` → `0x4215e6` → `0x48ba19`). Returns `Ok(None)`
    /// without changing the lot if `can_pick_up` refuses `id`.
    pub fn buy_pick_up(&mut self, id: u16) -> Result<Option<BuyCursor>, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if self.active_buy_cursor.is_some() {
            return Ok(None);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let lead = interpreter.lead_object(&self.world, id);
        let mut world = self.world.clone();
        let mut cursor = interpreter
            .buy_pick_up(&mut world, id)
            .map_err(OrderError::Refused)?;
        if let Some(cur) = &mut cursor {
            let token = alloc_buy_cursor_token();
            cur.token = token;
            let cursor_lead = interpreter.lead_object(&world, cur.cursor);
            let mut owned_ids = BTreeSet::new();
            crate::buy::collect_cursor_ids(cur, &mut owned_ids);
            owned_ids.insert(lead);
            owned_ids.remove(&cur.cursor);
            owned_ids.remove(&cursor_lead);
            self.active_buy_cursor = Some(ActiveBuyCursor {
                token,
                cursor_lead,
                held_lead: lead,
                existing: true,
                owned_ids,
                cursor: cur.clone(),
            });
            self.world = world;
        }
        Ok(cursor)
    }

    /// Reconciles the active [`BuyCursor`] against `world` (and optional
    /// history-mutated IDs `affected`): if the held object or any owned origin
    /// child was detached, deleted, or mutated by Undo/Redo, or if its `"Tile
    /// Cursor"` disappeared, immediately removes any orphaned `"Tile Cursor"`
    /// on `world` and returns `true` so the caller retires `active_buy_cursor`.
    fn reconcile_active_buy_cursor(
        &self,
        interpreter: &Interpreter<'_>,
        world: &mut World,
        affected: Option<&BTreeSet<u16>>,
    ) -> bool {
        let Some(active) = self.active_buy_cursor.as_ref() else {
            return false;
        };
        let cursor_missing = world
            .objects
            .get(&active.cursor_lead)
            .is_none_or(|o| o.guid != crate::TILE_CURSOR_GUID);
        let held_missing = !world.objects.contains_key(&active.held_lead);
        let affected_hit = affected.is_some_and(|ids| !ids.is_disjoint(&active.owned_ids));
        let detached_hit =
            active.existing && self.is_detached_history_object_in(world, active.held_lead);
        if cursor_missing || held_missing || affected_hit || detached_hit {
            if !cursor_missing {
                let _ = interpreter.buy_discard_tile_cursor_id(world, active.cursor_lead);
            }
            return true;
        }
        false
    }

    /// Reconciles `self.active_buy_cursor` against `self.world` directly.
    fn sync_active_buy_cursor(&mut self) {
        if self.active_buy_cursor.is_none() {
            return;
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let clear = self.reconcile_active_buy_cursor(&interpreter, &mut world, None);
        if clear {
            self.active_buy_cursor = None;
            self.world = world;
        }
    }

    /// Whether `cursor` matches the lot's single currently active [`BuyCursor`].
    pub(super) fn is_active_buy_cursor(&self, cursor: &BuyCursor) -> bool {
        cursor.token != 0
            && self.active_buy_cursor.as_ref().is_some_and(|active| {
                active.token == cursor.token
                    && active.cursor.cursor == cursor.cursor
                    && active.cursor.held == cursor.held
                    && active.existing == cursor.is_existing()
            })
    }

    /// Whether `cursor` is still an active [`BuyCursor`].
    fn is_live_buy_cursor(&self, cursor: &BuyCursor) -> bool {
        self.is_active_buy_cursor(cursor)
    }

    /// Whether `id` is currently detached/refunded (`!placed` and off-lot in
    /// `world`) in Buy Mode history (`buy_undo`, `buy_redo`, or `buy_orphans`).
    fn is_detached_history_object_in(&self, world: &World, id: u16) -> bool {
        self.buy_undo
            .iter()
            .chain(self.buy_redo.iter())
            .chain(self.buy_orphans.iter())
            .any(|p| {
                !p.placed
                    && p.object == id
                    && world.objects.get(&id).is_none_or(|o| o.position[0] < 0)
            })
    }

    /// Whether `id` is currently detached/refunded (`!placed` and off-lot) in
    /// Buy Mode history (`buy_undo`, `buy_redo`, or `buy_orphans`).
    fn is_detached_history_object(&self, id: u16) -> bool {
        self.is_detached_history_object_in(&self.world, id)
    }

    /// Returns a copy of `cursor` whose `origin.children` exclude any surface
    /// children that have already been detached/refunded by an intervening
    /// Undo/Sell so snapback never resurrects refunded children for free.
    pub(super) fn strip_detached_origin_children(&self, cursor: &BuyCursor) -> BuyCursor {
        fn prune(lot: &Lot, placement: &mut crate::BuyPlacement) {
            placement
                .children
                .retain(|c| !lot.is_detached_history_object(c.object));
            for child in &mut placement.children {
                prune(lot, child);
            }
        }
        let mut out = cursor.clone();
        if let Some(origin) = &mut out.origin {
            prune(self, origin);
        }
        out
    }

    /// Sells or deletes the held Buy Mode object (`0x487e18`):
    /// - Returns `Ok(false)` without mutating `world` if `can_delete` refuses
    ///   (or if `cursor` is a stale existing-object cursor whose held object
    ///   was already detached/refunded by Undo/Sell).
    /// - For an unpaid catalog preview, deletes both objects with `0` refund.
    /// - For a picked-up existing object, refunds `resale_value`, deletes only
    ///   `"Tile Cursor"`, leaves the sold object detached off-lot for Undo,
    ///   pushes a `BuyActionKind::Sell` undo record, and purges `buy_redo`.
    pub fn buy_sell(&mut self, cursor: &BuyCursor) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        if !self.is_live_buy_cursor(cursor) {
            return Ok(false);
        }
        let mut world = self.world.clone();
        let Some(record) = interpreter
            .buy_sell(&mut world, cursor)
            .map_err(OrderError::Refused)?
        else {
            return Ok(false);
        };
        if let Some(sell_record) = record {
            let mut keep = BTreeSet::new();
            crate::buy::collect_buy_ids(&self.buy_undo, &mut keep);
            crate::buy::collect_buy_ids(std::slice::from_ref(&sell_record), &mut keep);
            interpreter
                .buy_purge_detached(&mut world, &self.buy_redo, &keep)
                .map_err(OrderError::Refused)?;
            let mut build_redo_detached = Vec::new();
            for entry in &self.build_redo {
                build_redo_detached.extend_from_slice(entry.detached_objects());
            }
            interpreter
                .buy_purge_detached(&mut world, &build_redo_detached, &keep)
                .map_err(OrderError::Refused)?;
            self.world = world;
            keep_removed(&mut self.removed, &ui_effects);
            self.buy_undo.push(sell_record);
            self.buy_redo.clear();
            self.build_redo.clear();
            self.undo_order.push(HistoryKind::Buy);
            self.redo_order.clear();
        } else {
            self.world = world;
            keep_removed(&mut self.removed, &ui_effects);
        }
        self.active_buy_cursor = None;
        Ok(true)
    }

    /// Moves an active Buy Mode cursor and its held object to fine lot
    /// coordinates `fine` on `level` (`0x485a2e` → `0x421e72`).
    pub fn buy_move(
        &mut self,
        cursor: &mut BuyCursor,
        fine: [i32; 2],
        level: i32,
    ) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        let valid = interpreter
            .buy_move(&mut world, &mut next, fine, level)
            .map_err(OrderError::Refused)?;
        self.world = world;
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(valid)
    }

    /// Rotates an active Buy Mode cursor's held object to `direction`
    /// (`0x4226bc` → `0x421be4`) and re-evaluates placement.
    /// Turns the held Buy Mode object by signed `steps` of its turn step in
    /// one `cTSTileCursor::Turn(steps)` call (`0x486cb8` → `0x421be4`).
    pub fn buy_turn(&mut self, cursor: &mut BuyCursor, steps: i32) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        let valid = interpreter
            .buy_turn(&mut world, &mut next, steps)
            .map_err(OrderError::Refused)?;
        self.world = world;
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(valid)
    }

    /// Moves the held object to the next surface slot that takes it (the
    /// `/` and `?` keys, `0x486bd7`; [`Interpreter::buy_cycle_slot`]).
    /// Returns whether the key did anything.
    /// Refused while a co-op session is attached: the key changes the
    /// shared world, and no co-op command carries it.
    pub fn buy_cycle_slot(&mut self, cursor: &mut BuyCursor) -> Result<bool, OrderError> {
        self.ready()?;
        if self.coop.is_some() {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(
                    "cannot invoke local buy_cycle_slot while co-op session is attached".into(),
                ),
            }));
        }
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        let cycled = interpreter
            .buy_cycle_slot(&mut world, &mut next)
            .map_err(OrderError::Refused)?;
        self.world = world;
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(cycled)
    }

    pub fn buy_rotate(
        &mut self,
        cursor: &mut BuyCursor,
        direction: i16,
    ) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        let valid = interpreter
            .buy_rotate(&mut world, &mut next, direction)
            .map_err(OrderError::Refused)?;
        self.world = world;
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(valid)
    }

    /// Hides an active Buy Mode cursor off the lot when the pointer leaves
    /// the house view (`0x487d4e`).
    pub fn buy_hide(&mut self, cursor: &mut BuyCursor) -> Result<(), OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(());
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        interpreter
            .buy_hide(&mut world, &mut next)
            .map_err(OrderError::Refused)?;
        self.world = world;
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(())
    }

    /// Re-evaluates Buy Mode placement directly at the `"Tile Cursor"`'s
    /// physical `(x, y)` on `level` (`0x485b62..0x485bda` → `0x421e72`).
    pub fn buy_recheck(&mut self, cursor: &mut BuyCursor, level: i32) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        let valid = interpreter
            .buy_recheck(&mut world, &mut next, level)
            .map_err(OrderError::Refused)?;
        self.world = world;
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(valid)
    }

    /// Checks `Tile Cursor` fit in place on `level` and, if it fits, places at
    /// the cursor's physical `(x, y)` without an extra take-off (`0x485e59` →
    /// `0x485e72`).
    pub fn buy_put_if_fits(
        &mut self,
        cursor: &mut BuyCursor,
        level: i32,
    ) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        let valid = interpreter
            .buy_put_if_fits(&mut world, &mut next, level)
            .map_err(OrderError::Refused)?;
        self.world = world;
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(valid)
    }

    /// Commits a valid Buy Mode placement (`0x486ada` → `0x421a0e`, `0x46d91c`):
    /// deletes the `"Tile Cursor"`, places the held object permanently, runs
    /// OBJf function 11 (`USER_PLACEMENT`), deducts its price from household
    /// funds, and pushes an undo record (`0x486ada` → `0x493259`, clearing the
    /// redo stack and deleting any detached off-lot redo instances via
    /// `0x48c20e`). Returns the placed object's ID. On error, the lot is left
    /// unchanged so the caller still owns `cursor`.
    pub fn buy_commit(&mut self, cursor: &BuyCursor) -> Result<u16, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Err(OrderError::Refused(crate::Fault {
                object: cursor.held,
                at: None,
                trap: crate::Trap::invalid("cannot commit stale cursor for detached object".into()),
            }));
        }
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let purchase = interpreter
            .buy_commit_record(&mut world, cursor)
            .map_err(OrderError::Refused)?;
        let mut keep = BTreeSet::new();
        crate::buy::collect_buy_ids(&self.buy_undo, &mut keep);
        crate::buy::collect_buy_ids(std::slice::from_ref(&purchase), &mut keep);
        interpreter
            .buy_purge_detached(&mut world, &self.buy_redo, &keep)
            .map_err(OrderError::Refused)?;
        let mut build_redo_detached = Vec::new();
        for entry in &self.build_redo {
            build_redo_detached.extend_from_slice(entry.detached_objects());
        }
        interpreter
            .buy_purge_detached(&mut world, &build_redo_detached, &keep)
            .map_err(OrderError::Refused)?;
        let id = purchase.object;
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        self.buy_undo.push(purchase);
        self.buy_redo.clear();
        self.build_redo.clear();
        self.undo_order.push(HistoryKind::Buy);
        self.redo_order.clear();
        self.active_buy_cursor = None;
        Ok(id)
    }

    /// Whether there is a committed Buy Mode purchase to undo (`0x4cf074`).
    pub fn can_buy_undo(&self) -> bool {
        !self.buy_undo.is_empty()
    }

    /// Whether there is an undone Buy Mode purchase to redo (`0x4cf08c`).
    pub fn can_buy_redo(&self) -> bool {
        !self.buy_redo.is_empty()
    }

    /// Deletes any detached (off-lot) instances referenced by `dropped` from
    /// `self.world` one by one (`0x48c20e` / `0x48c258`). Any still-registered
    /// off-lot instance whose deletion faults is retained in `self.buy_orphans`
    /// so [`Lot::save`] never silently serializes a detached object.
    fn purge_buy_history(&mut self, dropped: &[crate::BuyPurchase], keep: &BTreeSet<u16>) {
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        for purchase in dropped {
            let mut next = self.world.clone();
            match interpreter.buy_purge_detached(&mut next, std::slice::from_ref(purchase), keep) {
                Ok(()) => {
                    self.world = next;
                    keep_removed(&mut self.removed, &ui_effects);
                }
                Err(_) => {
                    // A purge that failed deleted nothing.
                    ui_effects.take();
                    if self
                        .world
                        .objects
                        .get(&purchase.object)
                        .is_some_and(|o| o.position[0] < 0)
                        && !self.buy_orphans.iter().any(|p| p.object == purchase.object)
                    {
                        self.buy_orphans.push(purchase.clone());
                    }
                }
            }
        }
    }

    /// Undoes the most recent committed Buy Mode purchase (`0x4cf2e0` / event
    /// `0xec` → `0x4932fa` → `0x48bd21`): runs OBJf 12 (`USER_PICKUP`), takes
    /// the purchased object off-lot while keeping it registered for Redo
    /// (`0x435751` / `0x422ff5`), refunds its price to household funds and
    /// today's budget category, and pushes it onto the redo stack. Returns
    /// `Ok(false)` when nothing can be undone (clearing the undo stack if the
    /// top record could not be applied, matching `0x4932fa` → `0x493376`).
    pub fn buy_undo(&mut self) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy undo")?;
        if self.buy_undo.is_empty() {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let after_snap =
            if let Some(active) = self.active_buy_cursor.as_ref().filter(|a| a.existing) {
                let live = self.strip_detached_origin_children(&active.cursor);
                interpreter
                    .buy_cancel(&mut world, &live)
                    .map_err(OrderError::Refused)?;
                Some(world.clone())
            } else {
                None
            };
        let snapped_existing = after_snap.is_some();
        let mut purchase = self.buy_undo.pop().expect("checked non-empty");
        match interpreter.buy_undo_purchase(&mut world, &mut purchase) {
            Ok(true) => {
                let mut affected = BTreeSet::new();
                crate::buy::collect_buy_ids(std::slice::from_ref(&purchase), &mut affected);
                let clear = snapped_existing
                    || self.reconcile_active_buy_cursor(&interpreter, &mut world, Some(&affected));
                self.buy_redo.push(purchase);
                if let Some(pos) = self.undo_order.iter().rposition(|&k| k == HistoryKind::Buy) {
                    self.undo_order.remove(pos);
                }
                self.redo_order.push(HistoryKind::Buy);
                if clear {
                    self.active_buy_cursor = None;
                }
                self.world = world;
                keep_removed(&mut self.removed, &ui_effects);
                Ok(true)
            }
            Ok(false) => {
                if let Some(snapped) = after_snap {
                    self.world = snapped;
                    self.active_buy_cursor = None;
                }
                let mut dropped = std::mem::take(&mut self.buy_undo);
                dropped.push(purchase);
                self.undo_order.retain(|&k| k != HistoryKind::Buy);
                let mut keep = BTreeSet::new();
                crate::buy::collect_buy_ids(&self.buy_redo, &mut keep);
                for entry in self.build_undo.iter().chain(self.build_redo.iter()) {
                    crate::buy::collect_buy_ids(entry.detached_objects(), &mut keep);
                }
                self.purge_buy_history(&dropped, &keep);
                self.sync_active_buy_cursor();
                Ok(false)
            }
            Err(fault) => {
                if let Some(snapped) = after_snap {
                    self.world = snapped;
                    self.active_buy_cursor = None;
                }
                let mut dropped = std::mem::take(&mut self.buy_undo);
                dropped.push(purchase);
                self.undo_order.retain(|&k| k != HistoryKind::Buy);
                let mut keep = BTreeSet::new();
                crate::buy::collect_buy_ids(&self.buy_redo, &mut keep);
                for entry in self.build_undo.iter().chain(self.build_redo.iter()) {
                    crate::buy::collect_buy_ids(entry.detached_objects(), &mut keep);
                }
                self.purge_buy_history(&dropped, &keep);
                self.sync_active_buy_cursor();
                Err(OrderError::Refused(fault))
            }
        }
    }

    /// Redoes the most recently undone Buy Mode purchase (`0x4cf317` / event
    /// `0xed` → `0x493338` → `0x48bdfe`): reuses the detached registered
    /// instance (`0x48c07b..0x48c082`), runs `USER_PICKUP` (`0x48bfcb`),
    /// places it, runs `USER_PLACEMENT`, re-deducts its price, and pushes it
    /// back onto the undo stack. When placement is refused (`Ok(false)`),
    /// transfers the refused record to Undo while preserving remaining Redo
    /// entries (`0x48be72` → `0x493353`); on a VM fault (`Err`), clears the
    /// redo stack and deletes detached redo instances (`0x4933a9` → `0x48c20e`).
    pub fn buy_redo(&mut self) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy redo")?;
        if self.buy_redo.is_empty() {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let after_snap =
            if let Some(active) = self.active_buy_cursor.as_ref().filter(|a| a.existing) {
                let live = self.strip_detached_origin_children(&active.cursor);
                interpreter
                    .buy_cancel(&mut world, &live)
                    .map_err(OrderError::Refused)?;
                Some(world.clone())
            } else {
                None
            };
        let snapped_existing = after_snap.is_some();
        let mut purchase = self.buy_redo.pop().expect("checked non-empty");
        match interpreter.buy_redo_purchase(&mut world, &mut purchase) {
            Ok(true) => {
                let mut affected = BTreeSet::new();
                crate::buy::collect_buy_ids(std::slice::from_ref(&purchase), &mut affected);
                let clear = snapped_existing
                    || self.reconcile_active_buy_cursor(&interpreter, &mut world, Some(&affected));
                self.buy_undo.push(purchase);
                if let Some(pos) = self.redo_order.iter().rposition(|&k| k == HistoryKind::Buy) {
                    self.redo_order.remove(pos);
                }
                self.undo_order.push(HistoryKind::Buy);
                if clear {
                    self.active_buy_cursor = None;
                }
                self.world = world;
                keep_removed(&mut self.removed, &ui_effects);
                Ok(true)
            }
            Ok(false) => {
                // For a refused `Move` Redo (destination blocked), do NOT
                // publish the detached intermediate world: keep the owned
                // object safely on-lot at `before` so leaving Buy Mode never
                // deletes paid furniture. For a refused `Buy` Redo (`0x48be72`
                // -> `0x493353`), publish the world (which ran `0x48c0ea`) and
                // transfer the record to Undo while leaving remaining Redo
                // entries intact.
                let is_move = purchase.kind == crate::BuyActionKind::Move;
                if !is_move {
                    let clear = snapped_existing
                        || self.reconcile_active_buy_cursor(&interpreter, &mut world, None);
                    self.buy_undo.push(purchase);
                    if clear {
                        self.active_buy_cursor = None;
                    }
                    self.world = world;
                    keep_removed(&mut self.removed, &ui_effects);
                } else {
                    if let Some(snapped) = after_snap {
                        self.world = snapped;
                        self.active_buy_cursor = None;
                    }
                    self.buy_undo.push(purchase);
                    self.sync_active_buy_cursor();
                }
                if let Some(pos) = self.redo_order.iter().rposition(|&k| k == HistoryKind::Buy) {
                    self.redo_order.remove(pos);
                }
                self.undo_order.push(HistoryKind::Buy);
                Ok(false)
            }
            Err(fault) => {
                if let Some(snapped) = after_snap {
                    self.world = snapped;
                    self.active_buy_cursor = None;
                }
                let mut dropped = std::mem::take(&mut self.buy_redo);
                dropped.push(purchase);
                self.redo_order.retain(|&k| k != HistoryKind::Buy);
                let mut keep = BTreeSet::new();
                crate::buy::collect_buy_ids(&self.buy_undo, &mut keep);
                for entry in self.build_undo.iter().chain(self.build_redo.iter()) {
                    crate::buy::collect_buy_ids(entry.detached_objects(), &mut keep);
                }
                self.purge_buy_history(&dropped, &keep);
                self.sync_active_buy_cursor();
                Err(OrderError::Refused(fault))
            }
        }
    }

    /// Cancels an active Buy Mode cursor (`0x487191` / `0x487105`): deletes
    /// both `"Tile Cursor"` and an unpaid catalog object, or deletes `"Tile
    /// Cursor"` and snaps a picked-up existing object back to its pre-pickup
    /// placement (clearing the redo stack per `0x487191` → `0x4933a9`). On
    /// error, the lot is left unchanged so the caller still owns `cursor`.
    pub fn buy_cancel(&mut self, cursor: &BuyCursor) -> Result<(), OrderError> {
        self.ready()?;
        if !self.is_active_buy_cursor(cursor) {
            return Ok(());
        }
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let live = self.strip_detached_origin_children(cursor);
        interpreter
            .buy_cancel(&mut world, &live)
            .map_err(OrderError::Refused)?;
        if cursor.is_existing() {
            let mut keep = BTreeSet::new();
            crate::buy::collect_buy_ids(&self.buy_undo, &mut keep);
            keep.insert(interpreter.lead_object(&world, cursor.held));
            interpreter
                .buy_purge_detached(&mut world, &self.buy_redo, &keep)
                .map_err(OrderError::Refused)?;
            let mut build_redo_detached = Vec::new();
            for entry in &self.build_redo {
                build_redo_detached.extend_from_slice(entry.detached_objects());
            }
            interpreter
                .buy_purge_detached(&mut world, &build_redo_detached, &keep)
                .map_err(OrderError::Refused)?;
        }
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        if cursor.is_existing() {
            self.buy_redo.clear();
            self.build_redo.clear();
            self.redo_order.clear();
        }
        self.active_buy_cursor = None;
        Ok(())
    }

    /// Snaps a picked-up existing Buy Mode object back to its pre-pickup
    /// placement and deletes `"Tile Cursor"` WITHOUT clearing `self.buy_redo`,
    /// used before executing Undo/Redo (`Game::apply_buy_history`) so the Hand
    /// Tool never shares ownership with an Undo/Redo record.
    pub fn buy_snap_back(&mut self, cursor: &BuyCursor) -> Result<(), OrderError> {
        self.ready()?;
        if !self.is_active_buy_cursor(cursor) {
            return Ok(());
        }
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.move_objects,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let live = self.strip_detached_origin_children(cursor);
        interpreter
            .buy_cancel(&mut world, &live)
            .map_err(OrderError::Refused)?;
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        self.active_buy_cursor = None;
        Ok(())
    }

    /// Whether the Build Mode `"Wall Cursor"` handle `cursor` is currently live
    /// on this lot (matching both its monotonic token and its registered object ID).
    fn is_active_wall_cursor(&self, cursor: &crate::WallCursor) -> bool {
        cursor.token != 0
            && self
                .active_wall_cursor
                .as_ref()
                .is_some_and(|a| a.token == cursor.token && a.id == cursor.id)
    }

    /// Opens the Build Mode `"Wall Cursor"` (`0x00000439`, off-lot) with
    /// `data[0] = mode` (`0` = wall build, `1` = wall demolish, `2` = wallpaper,
    /// `3` = wall room-box), closing any previously active wall cursor first
    /// (`0x48b68b`, `0x48a66a`).
    pub fn build_cursor_open(&mut self, mode: i16) -> Result<crate::WallCursor, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Build mode")?;
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        if let Some(old) = self.active_wall_cursor.as_ref() {
            interpreter
                .build_cursor_close(&mut world, old)
                .map_err(OrderError::Refused)?;
        }
        let mut cursor = interpreter
            .build_cursor_open(&mut world, mode)
            .map_err(OrderError::Refused)?;
        cursor.token = alloc_buy_cursor_token();
        self.world = world;
        self.active_wall_cursor = Some(cursor.clone());
        Ok(cursor)
    }

    /// Moves/updates the active Build Mode `"Wall Cursor"` on the lot
    /// (`0x48b797`, `0x48a7e9`).
    pub fn build_cursor_move(
        &mut self,
        cursor: &mut crate::WallCursor,
        fine: [i32; 3],
        facing: Option<i16>,
        mode: Option<i16>,
    ) -> Result<(), OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Build mode")?;
        if !self.is_active_wall_cursor(cursor) {
            return Ok(());
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        interpreter
            .build_cursor_move(&mut world, &mut next, fine, facing, mode)
            .map_err(OrderError::Refused)?;
        self.world = world;
        self.active_wall_cursor = Some(next.clone());
        *cursor = next;
        Ok(())
    }

    /// Hides the active Build Mode `"Wall Cursor"` off-lot (`0x48b781`,
    /// `0x48a8ae`).
    pub fn build_cursor_hide(&mut self, cursor: &mut crate::WallCursor) -> Result<(), OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Build mode")?;
        if !self.is_active_wall_cursor(cursor) {
            return Ok(());
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        interpreter
            .build_cursor_hide(&mut world, &mut next)
            .map_err(OrderError::Refused)?;
        self.world = world;
        self.active_wall_cursor = Some(next.clone());
        *cursor = next;
        Ok(())
    }

    /// Closes and deletes the active Build Mode `"Wall Cursor"` (`0x48a6e5`).
    pub fn build_cursor_close(&mut self, cursor: &crate::WallCursor) -> Result<(), OrderError> {
        self.ready()?;
        if !self.is_active_wall_cursor(cursor) {
            return Ok(());
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        interpreter
            .build_cursor_close(&mut world, cursor)
            .map_err(OrderError::Refused)?;
        self.world = world;
        self.active_wall_cursor = None;
        Ok(())
    }

    /// Closes any active Build Mode `"Wall Cursor"` owned by this lot.
    pub fn build_cursor_close_active(&mut self) -> Result<(), OrderError> {
        if let Some(cur) = self.active_wall_cursor.clone() {
            self.build_cursor_close(&cur)?;
        }
        Ok(())
    }

    /// Commits a planned wall build or demolition to `self.world`, updating
    /// rooms, Architecture funds, and the unified Undo/Redo stack. Refuses
    /// while any Buy Mode cursor is active so a held/hidden existing object
    /// cannot lose its snapback wall and an unpaid preview cannot be sold.
    pub fn build_commit_wall(&mut self, plan: &crate::WallPlan) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Build edits")?;
        if self.active_buy_cursor.is_some() {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let Some(entry) = interpreter
            .build_commit_wall(&mut world, plan)
            .map_err(OrderError::Refused)?
        else {
            return Ok(false);
        };
        let mut keep = BTreeSet::new();
        crate::buy::collect_buy_ids(&self.buy_undo, &mut keep);
        for e in &self.build_undo {
            crate::buy::collect_buy_ids(e.detached_objects(), &mut keep);
        }
        crate::buy::collect_buy_ids(entry.detached_objects(), &mut keep);
        let mut build_redo_detached = Vec::new();
        for e in &self.build_redo {
            build_redo_detached.extend_from_slice(e.detached_objects());
        }
        interpreter
            .buy_purge_detached(&mut world, &self.buy_redo, &keep)
            .map_err(OrderError::Refused)?;
        interpreter
            .buy_purge_detached(&mut world, &build_redo_detached, &keep)
            .map_err(OrderError::Refused)?;
        let mut affected = BTreeSet::new();
        crate::buy::collect_buy_ids(entry.detached_objects(), &mut affected);
        let clear = self.reconcile_active_buy_cursor(&interpreter, &mut world, Some(&affected));
        if clear {
            self.active_buy_cursor = None;
        }
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        self.build_undo.push(entry);
        self.build_redo.clear();
        self.buy_redo.clear();
        self.undo_order.push(HistoryKind::Build);
        self.redo_order.clear();
        Ok(true)
    }

    /// Commits a planned floor edit to `self.world`, updating Architecture
    /// funds and the unified Undo/Redo stack.
    pub fn build_commit_floor(&mut self, plan: &crate::FloorPlan) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Build edits")?;
        if self.active_buy_cursor.is_some() {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let Some(entry) = interpreter
            .build_commit_floor(&mut world, plan)
            .map_err(OrderError::Refused)?
        else {
            return Ok(false);
        };
        let mut keep = BTreeSet::new();
        crate::buy::collect_buy_ids(&self.buy_undo, &mut keep);
        for e in &self.build_undo {
            crate::buy::collect_buy_ids(e.detached_objects(), &mut keep);
        }
        let mut build_redo_detached = Vec::new();
        for e in &self.build_redo {
            build_redo_detached.extend_from_slice(e.detached_objects());
        }
        interpreter
            .buy_purge_detached(&mut world, &self.buy_redo, &keep)
            .map_err(OrderError::Refused)?;
        interpreter
            .buy_purge_detached(&mut world, &build_redo_detached, &keep)
            .map_err(OrderError::Refused)?;
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        self.build_undo.push(entry);
        self.build_redo.clear();
        self.buy_redo.clear();
        self.undo_order.push(HistoryKind::Build);
        self.redo_order.clear();
        Ok(true)
    }

    /// Commits a planned wallpaper edit to `self.world`, updating Architecture
    /// funds and the unified Undo/Redo stack.
    pub fn build_commit_wallpaper(
        &mut self,
        plan: &crate::WallpaperPlan,
    ) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Build edits")?;
        if self.active_buy_cursor.is_some() {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let Some(entry) = interpreter
            .build_commit_wallpaper(&mut world, plan)
            .map_err(OrderError::Refused)?
        else {
            return Ok(false);
        };
        let mut keep = BTreeSet::new();
        crate::buy::collect_buy_ids(&self.buy_undo, &mut keep);
        for e in &self.build_undo {
            crate::buy::collect_buy_ids(e.detached_objects(), &mut keep);
        }
        let mut build_redo_detached = Vec::new();
        for e in &self.build_redo {
            build_redo_detached.extend_from_slice(e.detached_objects());
        }
        interpreter
            .buy_purge_detached(&mut world, &self.buy_redo, &keep)
            .map_err(OrderError::Refused)?;
        interpreter
            .buy_purge_detached(&mut world, &build_redo_detached, &keep)
            .map_err(OrderError::Refused)?;
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        self.build_undo.push(entry);
        self.build_redo.clear();
        self.buy_redo.clear();
        self.undo_order.push(HistoryKind::Build);
        self.redo_order.clear();
        Ok(true)
    }

    /// Whether there is any committed Buy or Build Mode action available to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo_order.is_empty() || !self.buy_undo.is_empty() || !self.build_undo.is_empty()
    }

    /// Whether there is any undone Buy or Build Mode action available to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo_order.is_empty() || !self.buy_redo.is_empty() || !self.build_redo.is_empty()
    }

    /// Undoes the most recent Buy or Build Mode action in chronological order.
    pub fn undo(&mut self) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy/Build undo")?;
        let kind = match self.undo_order.last().copied() {
            Some(k) => k,
            None if !self.buy_undo.is_empty() => HistoryKind::Buy,
            None if !self.build_undo.is_empty() => HistoryKind::Build,
            None => return Ok(false),
        };
        match kind {
            HistoryKind::Buy => self.buy_undo(),
            HistoryKind::Build => {
                if self.build_undo.is_empty() {
                    self.undo_order.pop();
                    return Ok(false);
                }
                let sounds = RefCell::new(Vec::new());
                let ui_effects = RefCell::new(Vec::new());
                let interpreter = Interpreter {
                    floor_categories: Some(self.architecture_prices.floor_categories()),
                    sounds: Some(&sounds),
                    ui_effects: Some(&ui_effects),
                    view_rotation: self.view_rotation,
                    view_centre: self.view_centre,
                    nonzero_low_pointer_checks: (self.coop.is_none()
                        && !self.nonzero_low_pointer_checks.is_empty())
                    .then_some(&self.nonzero_low_pointer_checks),
                    live_pip: self.coop.is_some() || self.live_pip,
                    ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
                };
                let mut world = self.world.clone();
                let after_snap =
                    if let Some(active) = self.active_buy_cursor.as_ref().filter(|a| a.existing) {
                        let live = self.strip_detached_origin_children(&active.cursor);
                        interpreter
                            .buy_cancel(&mut world, &live)
                            .map_err(OrderError::Refused)?;
                        Some(world.clone())
                    } else {
                        None
                    };
                let snapped_existing = after_snap.is_some();
                let mut entry = self.build_undo.pop().expect("checked non-empty");
                match interpreter.build_undo_entry(&mut world, &mut entry) {
                    Ok(true) => {
                        let mut affected = BTreeSet::new();
                        crate::buy::collect_buy_ids(entry.detached_objects(), &mut affected);
                        let clear = snapped_existing
                            || self.reconcile_active_buy_cursor(
                                &interpreter,
                                &mut world,
                                Some(&affected),
                            );
                        if clear {
                            self.active_buy_cursor = None;
                        }
                        self.world = world;
                        keep_removed(&mut self.removed, &ui_effects);
                        self.build_redo.push(entry);
                        if let Some(pos) = self
                            .undo_order
                            .iter()
                            .rposition(|&k| k == HistoryKind::Build)
                        {
                            self.undo_order.remove(pos);
                        }
                        self.redo_order.push(HistoryKind::Build);
                        Ok(true)
                    }
                    Ok(false) => {
                        if let Some(snapped) = after_snap {
                            self.world = snapped;
                            self.active_buy_cursor = None;
                        }
                        self.build_undo.push(entry);
                        Ok(false)
                    }
                    Err(fault) => {
                        if let Some(snapped) = after_snap {
                            self.world = snapped;
                            self.active_buy_cursor = None;
                        }
                        self.build_undo.push(entry);
                        Err(OrderError::Refused(fault))
                    }
                }
            }
        }
    }

    /// Redoes the most recently undone Buy or Build Mode action in chronological
    /// order.
    pub fn redo(&mut self) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy/Build redo")?;
        let kind = match self.redo_order.last().copied() {
            Some(k) => k,
            None if !self.buy_redo.is_empty() => HistoryKind::Buy,
            None if !self.build_redo.is_empty() => HistoryKind::Build,
            None => return Ok(false),
        };
        match kind {
            HistoryKind::Buy => self.buy_redo(),
            HistoryKind::Build => {
                if self.build_redo.is_empty() {
                    self.redo_order.pop();
                    return Ok(false);
                }
                let sounds = RefCell::new(Vec::new());
                let ui_effects = RefCell::new(Vec::new());
                let interpreter = Interpreter {
                    floor_categories: Some(self.architecture_prices.floor_categories()),
                    sounds: Some(&sounds),
                    ui_effects: Some(&ui_effects),
                    view_rotation: self.view_rotation,
                    view_centre: self.view_centre,
                    nonzero_low_pointer_checks: (self.coop.is_none()
                        && !self.nonzero_low_pointer_checks.is_empty())
                    .then_some(&self.nonzero_low_pointer_checks),
                    live_pip: self.coop.is_some() || self.live_pip,
                    ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
                };
                let mut world = self.world.clone();
                let after_snap =
                    if let Some(active) = self.active_buy_cursor.as_ref().filter(|a| a.existing) {
                        let live = self.strip_detached_origin_children(&active.cursor);
                        interpreter
                            .buy_cancel(&mut world, &live)
                            .map_err(OrderError::Refused)?;
                        Some(world.clone())
                    } else {
                        None
                    };
                let snapped_existing = after_snap.is_some();
                let mut entry = self.build_redo.pop().expect("checked non-empty");
                match interpreter.build_redo_entry(&mut world, &mut entry) {
                    Ok(true) => {
                        let mut affected = BTreeSet::new();
                        crate::buy::collect_buy_ids(entry.detached_objects(), &mut affected);
                        let clear = snapped_existing
                            || self.reconcile_active_buy_cursor(
                                &interpreter,
                                &mut world,
                                Some(&affected),
                            );
                        if clear {
                            self.active_buy_cursor = None;
                        }
                        self.world = world;
                        keep_removed(&mut self.removed, &ui_effects);
                        self.build_undo.push(entry);
                        if let Some(pos) = self
                            .redo_order
                            .iter()
                            .rposition(|&k| k == HistoryKind::Build)
                        {
                            self.redo_order.remove(pos);
                        }
                        self.undo_order.push(HistoryKind::Build);
                        Ok(true)
                    }
                    Ok(false) => {
                        if let Some(snapped) = after_snap {
                            self.world = snapped;
                            self.active_buy_cursor = None;
                        }
                        self.build_redo.push(entry);
                        Ok(false)
                    }
                    Err(fault) => {
                        if let Some(snapped) = after_snap {
                            self.world = snapped;
                            self.active_buy_cursor = None;
                        }
                        self.build_redo.push(entry);
                        Err(OrderError::Refused(fault))
                    }
                }
            }
        }
    }

    /// Replace the pending answers with an explicit replay, one entry
    /// per dialog shown, including one-button notices. Supply the bitmap
    /// ID only when the replay calls for a wait-check publication
    /// (0x4764fe). An exhausted replay leaves the next dialog unanswered.
    /// Call between steps, before the lot is waiting for an answer.
    /// The loaders' `&[u8]` lists still answer only dialogs with choices.
    pub fn replay_dialogs(&mut self, answers: &[Answer]) -> Result<(), OrderError> {
        self.ready()?;
        self.player = Answers::replay(answers);
        Ok(())
    }

    /// From now on, a dialog with no answer left in the list waits for
    /// the player (0x436da0). The step returns [`StepError::Asking`] and
    /// the lot stays ready to retry the tick. The window turns this on.
    ///
    /// The tick runs again once [`Lot::answer`] has the answer. A tick
    /// runs the same from the same lot, so it reaches the same dialog,
    /// and the lot then goes on as if the answer had been queued before
    /// the tick.
    pub fn wait_for_answers(&mut self) {
        self.asks = true;
    }

    /// The dialog the lot waits on, if it waits.
    pub fn asking(&self) -> Option<&Asking> {
        self.asking.as_deref()
    }

    /// The special panel (`Dialog` kinds `5..=15`) the lot waits on, if it waits.
    pub fn asking_special_panel(&self) -> Option<&AskingSpecialPanel> {
        self.asking_special_panel.as_deref()
    }

    /// Registry special-panel slots (`cObjectRegistry +0xe8..=+0x10c`).
    pub fn special_panels(&self) -> &SpecialPanels {
        &self.special_panels
    }

    /// Answers the dialog the lot waits on with `answer` (the status its
    /// button gives: 2 the first, 3 the second, 4 the third). The window
    /// can include the activated button's bitmap ID in an [`Answer`].
    /// The next step runs the tick again and gives it this answer; until
    /// then the lot is as it was before that tick and takes no orders.
    pub fn answer(&mut self, answer: impl Into<Answer>) -> Result<(), AnswerError> {
        self.answer_inner(answer.into(), true)
    }

    pub(crate) fn answer_inner(
        &mut self,
        answer: Answer,
        probe_emergency: bool,
    ) -> Result<(), AnswerError> {
        let asking = self.asking.as_ref().ok_or(AnswerError::NotAsked)?;
        let offered = asking.shown.answers;
        if !offered.contains(&answer.status) {
            return Err(AnswerError::NotOffered {
                answer: answer.status,
                offered,
            });
        }
        let emergency = !asking.world.fires.is_empty();
        self.player.push_back_answer(answer);
        self.asking = None;
        self.answered = true;
        self.answered_emergency |= emergency;
        if probe_emergency
            && !self.answered_emergency
            && self.world.fires.is_empty()
            && self.player.len() + self.special_panel_responses.len() > 1
        {
            let play = self.coop.as_ref().is_none_or(|c| c.play_mode);
            self.probe_answered_emergency(play);
        }
        Ok(())
    }

    /// Answers the special panel (`Dialog` kinds `5..=15`) the lot waits on.
    /// The next step replays that tick and supplies `response` where the
    /// original modal panel waited (`0x4413e1..0x442320` or `0x4518e2`/`0x451946`).
    pub fn answer_special_panel(
        &mut self,
        response: SpecialPanelResponse,
    ) -> Result<(), SpecialPanelAnswerError> {
        self.answer_special_panel_inner(response, true)
    }

    pub(crate) fn answer_special_panel_inner(
        &mut self,
        response: SpecialPanelResponse,
        probe_emergency: bool,
    ) -> Result<(), SpecialPanelAnswerError> {
        let asking = self
            .asking_special_panel
            .as_ref()
            .ok_or(SpecialPanelAnswerError::NotAsked)?;
        if !asking.shown.request.accepts(&response) {
            return Err(SpecialPanelAnswerError::WrongResponse {
                expected_kind: asking.shown.request.kind(),
                given: response,
            });
        }
        let emergency = !asking.world.fires.is_empty();
        self.special_panel_responses.push_back(response);
        self.asking_special_panel = None;
        self.answered = true;
        self.answered_emergency |= emergency;
        if probe_emergency
            && !self.answered_emergency
            && self.world.fires.is_empty()
            && self.player.len() + self.special_panel_responses.len() > 1
        {
            let play = self.coop.as_ref().is_none_or(|c| c.play_mode);
            self.probe_answered_emergency(play);
        }
        Ok(())
    }

    /// Appends scripted responses for upcoming special panels (`Dialog` kinds
    /// `5..=15`), for headless stepping and automated sweeps.
    pub fn queue_special_panel_responses(
        &mut self,
        responses: &[SpecialPanelResponse],
    ) -> Result<(), OrderError> {
        self.ready()?;
        self.special_panel_responses
            .extend(responses.iter().cloned());
        Ok(())
    }

    /// Whether a blocking dialog or special panel has already been answered and
    /// its interrupted tick is ready to replay on the next step.
    pub fn has_answered_dialog(&self) -> bool {
        self.answered && self.asking.is_none() && self.asking_special_panel.is_none()
    }

    /// Panel mode that will be active offline once any deferred post-co-op
    /// dialog replay completes, or [`Self::mode`] otherwise.
    pub fn effective_offline_mode(&self) -> PanelMode {
        self.deferred_offline_sync
            .and_then(|sync| sync.mode)
            .unwrap_or_else(|| self.mode())
    }

    fn apply_deferred_offline_sync(&mut self) {
        let Some(sync) = self.deferred_offline_sync.take() else {
            return;
        };
        if let Some(mode) = sync.mode
            && self.mode() != mode
            && self.set_mode(mode).is_err()
        {
            crate::buy::write_mode_global(&mut self.world, mode);
        }
        if sync.manual_pause {
            self.world.pause();
        } else {
            self.world.unpause();
        }
    }

    /// Whether the lot takes a player's input.
    pub(crate) fn ready(&self) -> Result<(), OrderError> {
        if self.halted {
            return Err(OrderError::Halted);
        }
        if self.asking.is_some() || self.asking_special_panel.is_some() || self.answered {
            return Err(OrderError::Asking);
        }
        if self.load.finished.is_none() {
            return Err(OrderError::Incomplete);
        }
        Ok(())
    }

    /// The lot's state.
    /// Takes each object deleted outside a lot update since the last
    /// call, in deletion order ([`Lot::removed`]).
    pub fn take_removed(&mut self) -> Vec<u16> {
        std::mem::take(&mut self.removed)
    }

    /// Marks the transient simulator auto-save request flag (`cSimulator + 0xe0`,
    /// `0x46dc55`) so the shell drains and executes a lot save (`0x46dab4` ->
    /// `0x4f26cf`) after the tick loop without altering `World` or world hashes.
    pub fn request_auto_save(&mut self) {
        self.auto_save_requested = true;
    }

    /// Whether a transient simulator auto-save request (`cSimulator + 0xe0`) is
    /// currently pending.
    pub fn auto_save_requested(&self) -> bool {
        self.auto_save_requested
    }

    /// Drains and clears the transient simulator auto-save request flag
    /// (`0x46daa5..0x46dabf`), returning whether a save was requested.
    pub fn take_auto_save_requested(&mut self) -> bool {
        std::mem::replace(&mut self.auto_save_requested, false)
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    /// The lot's routing history, which the House panel's Layout rating
    /// reads ([`World::routing_history`]).
    pub fn routing_history(&self) -> &sims_sim::HouseUsage {
        self.world.routing_history()
    }

    /// The floor and wall catalogs the lot's patterns are keyed by: the
    /// ones the load built, so a reader prices or draws the patterns the
    /// load gave the keys to.
    pub fn surfaces(&self) -> &Surfaces {
        &self.surfaces
    }

    /// The linked code and the catalog, for reading what an object is.
    pub fn program(&self) -> &Program {
        &self.program
    }

    /// Whether the lot is residential (0x40745f), as the idle loop and
    /// the live panel's House button ask.
    pub fn residential(&self) -> bool {
        residential(&self.world, &self.program)
    }

    /// Editable lot name shown in the edit-mode Save Card (`cWinEditLotInfo`,
    /// `0x50e1f8..0x50e42c`), loaded from `*Desc.iff` `STR# (2000 + lot_id)`
    /// and persisted in [`save::Saved`].
    pub fn lot_name(&self) -> &str {
        &self.lot_name
    }

    /// Editable lot description shown in the edit-mode Save Card
    /// (`cWinEditLotInfo`, `0x50e1f8..0x50e42c`), loaded from `*Desc.iff`
    /// `STR# (2000 + lot_id)` and persisted in [`save::Saved`].
    pub fn lot_description(&self) -> &str {
        &self.lot_description
    }

    /// Updates the lot's name and description after accepting the edit-mode
    /// Save Card (`0x50e28f..0x50e42c`), so [`Lot::save`] persists both edits.
    pub fn set_lot_info(&mut self, name: String, description: String) {
        self.lot_name = name;
        self.lot_description = description;
    }

    /// Writes `sign` into person `person`'s data 70, the sign of the zodiac,
    /// where the word is 0, as the live panel does when it shows the person
    /// (`0x51cd2d..0x51cd44`). Returns whether it wrote. The interface does
    /// this between updates, whatever the lot is doing, so it is no order.
    pub fn save_sign(&mut self, person: u16, sign: i16) -> bool {
        let Some(word) = self
            .world
            .objects
            .get_mut(&person)
            .and_then(|o| o.person.as_mut())
            .and_then(|p| p.data.get_mut(SIGN))
        else {
            return false;
        };
        if *word != 0 {
            return false;
        }
        *word = sign;
        true
    }

    /// Writes `sign` into data word 70 (the sign of the zodiac) of the person
    /// or off-lot neighbor record resolved by `0x4ea662` (`0x4e9608` first live
    /// person of `guid`, else `0x4ea192` first neighbor record of `guid`),
    /// where the word is `0`, as the Relationships card balloon does
    /// (`0x528c6d..0x528c9c`). Returns whether it wrote.
    pub fn save_sign_for_guid(&mut self, guid: u32, sign: i16) -> bool {
        let on_lot_id = if !self.world.people.is_empty() {
            self.world.people.iter().copied().find(|id| {
                self.world
                    .objects
                    .get(id)
                    .is_some_and(|o| o.guid == guid && o.person.is_some())
            })
        } else {
            self.world
                .objects
                .values()
                .find(|o| o.guid == guid && o.person.is_some())
                .map(|o| o.id)
        };
        if let Some(person) = on_lot_id {
            return self.save_sign(person, sign);
        }
        let Some(word) = self
            .world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|r| r.guid == guid)
            .and_then(|r| r.data.get_mut(SIGN))
        else {
            return false;
        };
        if *word != 0 {
            return false;
        }
        *word = sign;
        true
    }

    /// The current lot number (`world.globals[10]`, house `+0x24`).
    pub fn lot_id(&self) -> i16 {
        self.world.globals.get(10).copied().unwrap_or(0)
    }

    /// The current lot's zoning code (`0x42b9e3`: 1 residential, 2 community/
    /// Studio Town, 0 unzoned; lot 0 returns 1).
    pub fn lot_zoning(&self) -> Option<i32> {
        lot_zoning(&self.program, self.lot_id())
    }

    /// Updates lot global 30 (`Free Will`, `0x432220..0x432242` ->
    /// `0x46d9c4(0x1e, al)`). Unlike gameplay orders, Free Will is a direct
    /// preference write that also applies while waiting on or replaying an
    /// answered dialog snapshot.
    pub fn set_free_will(&mut self, enabled: bool) -> Result<(), OrderError> {
        if self.halted {
            return Err(OrderError::Halted);
        }
        if self.load.finished.is_none() {
            return Err(OrderError::Incomplete);
        }
        let value = i16::from(enabled);
        if let Some(slot) = self.world.globals.get_mut(30) {
            *slot = value;
        }
        if let Some(asking) = &mut self.asking
            && let Some(slot) = asking.world.globals.get_mut(30)
        {
            *slot = value;
        }
        if let Some(asking) = &mut self.asking_special_panel
            && let Some(slot) = asking.world.globals.get_mut(30)
        {
            *slot = value;
        }
        Ok(())
    }

    /// Sets lot global 32 (`BUDGET_MODE` / `[lot + 0x50]`, `0x4f1bd9..0x4f1be5`)
    /// so edit-mode lots receive the native §999,999 budget (`0x46d8c9`).
    /// Never clears `world.fires` so live cheats like `map_edit on` cannot
    /// bypass an active emergency lock.
    pub fn set_edit_budget(&mut self, enabled: bool) {
        let value = i16::from(enabled);
        if let Some(slot) = self.world.globals.get_mut(32) {
            *slot = value;
        }
        if let Some(asking) = &mut self.asking
            && let Some(slot) = asking.world.globals.get_mut(32)
        {
            *slot = value;
        }
        if let Some(asking) = &mut self.asking_special_panel
            && let Some(slot) = asking.world.globals.get_mut(32)
        {
            *slot = value;
        }
    }

    /// Clears stale `Load`-time emergency entries from `world.fires` when
    /// booting an unoccupied unzoned destination lot into edit mode (matching
    /// `0x4f1ff2 -> 0x445cd7 -> 0x445e2e`). Does nothing and returns `false` on
    /// any occupied, zoned, already-stepped, or suspended-dialog lot so callers
    /// cannot use it to bypass an active emergency lock.
    pub fn clear_load_emergencies(&mut self) -> bool {
        let vacant_unzoned_boot = self.world.globals.get(9).copied().unwrap_or(0) == 0
            && self.lot_zoning().unwrap_or(0) == 0
            && matches!(self.lot_id(), 21..=30 | 40..=49 | 81..=99)
            && self.ticks == 0
            && self.asking.is_none()
            && self.asking_special_panel.is_none()
            && !self.answered;
        if !vacant_unzoned_boot {
            return false;
        }
        self.world.fires.clear();
        true
    }

    /// The text entered in the last answered kind 3 text-prompt dialog
    /// (`0x451a6b..0x451a85` -> global `[0x6e4ac0]`).
    pub fn last_dialog_text(&self) -> &str {
        &self.last_dialog_text
    }

    /// The catalog name assigned to a Make New Character GUID (`0x44b0a8..0x44b0fc`).
    pub fn character_name(&self, guid: u32) -> Option<&str> {
        self.character_names.get(&guid).map(String::as_str)
    }

    /// All runtime catalog names assigned to Make New Character GUIDs
    /// (`0x44b0a8..0x44b0fc`, `0x44b18a..0x44b1cc`), for HUD face/name sync.
    pub fn character_names(&self) -> &BTreeMap<u32, String> {
        &self.character_names
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// The house view's rotation, 0 to 3 (the scene at 0x6e5528, +0x84),
    /// which Generic Sims Call routine 12 reads (0x44fdb8, 0x434f58).
    pub fn view_rotation(&self) -> u8 {
        self.view_rotation
    }

    /// The house file's saved `HOUS 0` camera direction, 0 to 3
    /// ([`opening_rotation`]), which pairs with level 1's stored road-dash
    /// floor IDs (`10` and `11`, `0x4a861f`, `0x4a87b1`–`0x4a87dc`). Unlike
    /// [`Lot::view_rotation`], this does not change when the camera turns
    /// because the lot's floor array is not mutated on rotation.
    pub fn floor_rotation(&self) -> u8 {
        self.floor_rotation
    }

    /// Turns the house view to `rotation` (taken modulo 4). It is the
    /// player's choice, not the lot's, but the simulation reads it, so it
    /// is an input like an order: the game window sets it whenever its
    /// camera turns, between steps, and a recording of play must note
    /// each change. The load starts it at the house's saved camera
    /// direction ([`opening_rotation`]).
    pub fn set_view_rotation(&mut self, rotation: u8) {
        self.view_rotation = rotation & 3;
    }

    /// Rotates the house view to `rotation` (taken modulo 4), mirroring
    /// `0x4a7dfe` (`HouseView::SetRotation` with `force = false`): when the
    /// rotation changes, every visible person's animator is refreshed at the
    /// lot's current tick (`0x4a7f9b` -> `0x4b1bda`,
    /// `HouseView::RefreshAllPeople`) using `VIEW_LEVEL`. Returns whether the
    /// rotation changed.
    pub fn rotate_view(&mut self, rotation: u8) -> Result<bool, OrderError> {
        self.rotate_view_at_level(rotation, VIEW_LEVEL)
    }

    /// Like [`Lot::rotate_view`], refreshing visible people against the
    /// house view's active floor `level` (`[house_view + 0x18]` in `0x4b1bda`,
    /// clamped to `>= 1`).
    pub fn rotate_view_at_level(&mut self, rotation: u8, level: i8) -> Result<bool, OrderError> {
        self.ready()?;
        if self.coop.is_some() {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(
                    "cannot invoke local rotate_view while co-op session is attached".into(),
                ),
            }));
        }
        let next = rotation & 3;
        if next == self.view_rotation {
            return Ok(false);
        }
        let mut world = self.world.clone();
        let interpreter = Interpreter {
            view_rotation: next,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let _ = interpreter
            .refresh_visible_people(&mut world, level.max(1))
            .map_err(|(object, trap)| {
                OrderError::Refused(crate::Fault {
                    object,
                    at: None,
                    trap,
                })
            })?;
        self.view_rotation = next;
        self.world = world;
        Ok(true)
    }

    /// The tile at the house view's centre, if known
    /// ([`Lot::set_view_centre`]).
    pub fn view_centre(&self) -> Option<[i8; 2]> {
        self.view_centre
    }

    /// Sets the view-rotated tile pick at the house view's centre, `None`
    /// for not known: the pick a dialog's portrait resolves into its search
    /// start (`0x4e96dd`, `0x4347f0`, `0x4a677c`, `0x4a7b58`, bounds-checked
    /// at `0x434891` and un-rotated at `0x43491c`;
    /// [`crate::Interpreter::view_centre`]). Because the simulation reads it,
    /// it is an input like [`Lot::set_view_rotation`]: the view that shows
    /// the lot sets it whenever its camera moves, and a recording of play
    /// must note each change. Where it is not known and the tile searched
    /// from would change what the portrait does, the step fails as an
    /// unported branch does. [`Lot::load`] leaves it not known (which camera
    /// the original opens a house with is not traced); [`Lot::load_viewed`]
    /// takes it.
    pub fn set_view_centre(&mut self, centre: Option<[i8; 2]>) {
        self.view_centre = centre;
    }

    /// What the load did.
    pub fn load_report(&self) -> &LoadReport {
        &self.load
    }

    /// Ticks run so far.
    pub fn ticks(&self) -> u32 {
        self.ticks
    }
}

/// Keeps the deletions an edit's interpreter announced (`0x87`,
/// [`crate::UiEffectEvent::Removed`]) once the edit commits
/// ([`Lot::removed`]).
fn keep_removed(removed: &mut Vec<u16>, effects: &RefCell<Vec<crate::UiEffectEvent>>) {
    removed.extend(
        effects
            .take()
            .into_iter()
            .filter_map(|effect| match effect {
                crate::UiEffectEvent::Removed { object } => Some(object),
                _ => None,
            }),
    );
}

#[cfg(test)]
mod tests {
    use super::{Answers, Finished, Frames, LoadReport, Lot, OrderError, StepError};
    use crate::Program;
    use crate::play::Play;
    use sims_content::Catalog;
    use sims_sim::World;
    use sims_sim::motives::{Curve, Rates, Tuning};
    use std::collections::BTreeMap;

    thread_local! {
        /// Set while a test steps a lot with the snapshot an interactive
        /// tick kept before [`super::Rollback`] ([`super::full_clone_rollback`]).
        pub(super) static FULL_CLONE_ROLLBACK: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
    }

    /// A lot with no code, whose load finished (or not), drawing frames
    /// as `frames` says.
    fn lot(world: World, finished: bool, frames: Frames) -> Lot {
        let load = LoadReport {
            finished: finished.then_some(Finished {
                indicators_made: false,
                sim: None,
                counted: 0,
            }),
            ..LoadReport::default()
        };
        let start = world.ticks;
        let loaded = world.hash();
        let program = Program {
            global: 0,
            libraries: BTreeMap::new(),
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
        let catalog = std::sync::Arc::new(Catalog {
            global: 0,
            objects: Vec::new(),
            by_guid: BTreeMap::new(),
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        });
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
            tuning: None,
            player: Answers::default(),
            frames,
            ticks: 0,
            start,
            load,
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
            loaded,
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
            nonzero_low_pointer_checks: std::collections::BTreeSet::new(),
            deferred_joiners: None,
        }
    }

    fn tuning() -> Tuning {
        let rates = || Rates::from_lookup(0, |_| None);
        let curve = |motive| Curve::parse(motive, "(-100;1)(100;1)", 8);
        Tuning {
            rates: [rates(), rates(), rates()],
            adult_mood: vec![curve(7)],
            child_mood: vec![curve(7)],
        }
    }

    /// `0x46cfb3`: a residential lot keeps both saved streams; a lot zoned
    /// otherwise reseeds the lot stream, then the global one, from the
    /// host clock (`0x46d0d3`, `0x46d0db`), which the port reads as the
    /// saved tick count. Lot 0 is residential whatever the table says.
    #[test]
    fn a_lot_not_zoned_residential_reseeds_both_streams_on_load() {
        let mut program = Program {
            global: 0,
            libraries: BTreeMap::new(),
            semi_globals: BTreeMap::new(),
            careers: None,
            career_texts_end: false,
            labels_hold_no_token: false,
            zoning: BTreeMap::from([(1, 1), (21, 2)]),
            animations: Default::default(),
            people: Default::default(),
            icon_frames: None,
            wardrobe: None,
            ordered_wardrobe: None,
            character_files: Default::default(),
            expansions: 0,
            characters: Default::default(),
        };
        let simulator = |lot: i16| {
            let mut globals = vec![0; 32];
            globals[10] = lot;
            sims_formats::lot::Simulator {
                version: 0x49,
                globals,
                ticks: 0x1234_5678,
                scheduler_cursor: 0,
                funds: 0,
                lot_rng: 0xaaaa,
                global_rng: 0xbbbb,
                pending_funds: 0,
                lot_value: 0,
                objects_value: 0,
                architecture_value: 0,
                budget_days: Vec::new(),
                tail: Vec::new(),
            }
        };
        let streams = |lot: i16, program: &Program| {
            let mut world = World::empty();
            super::read_simulator(&mut world, &simulator(lot), program, None);
            (world.lot_rng.state(), world.global_rng.state())
        };
        assert_eq!(streams(1, &program), (0xaaaa, 0xbbbb));
        assert_eq!(streams(0, &program), (0xaaaa, 0xbbbb));
        assert_eq!(streams(21, &program), (0x1234_5678, 0x1234_5678));
        // A lot the table doesn't zone isn't residential either.
        assert_eq!(streams(30, &program), (0x1234_5678, 0x1234_5678));
        program.zoning.insert(21, 1);
        assert_eq!(streams(21, &program), (0xaaaa, 0xbbbb));
    }

    #[test]
    fn the_idle_loop_runs_a_residential_lot_nobody_lives_on_at_1000() {
        let mut world = World::empty();
        world.globals[16] = 760;
        world.globals[18] = -1;
        let mut lot = lot(world, true, Frames::default());
        lot.tuning = Some(tuning());
        assert!(super::residential(&lot.world, &lot.program));
        lot.step().expect("empty residential lot steps cleanly");
        assert_eq!(lot.world.speed(), 1000);
        assert_eq!(lot.world.globals[18], 760);
        // A lot with no zoning is not residential: the idle loop leaves
        // its speed alone.
        lot.world.globals[10] = 7;
        assert!(!super::residential(&lot.world, &lot.program));
    }

    #[test]
    fn the_idle_loops_speed_is_set_between_ticks_and_a_speed_set_after_stands() {
        let mut world = World::empty();
        world.globals[16] = 760;
        world.globals[18] = -1;
        let mut lot = lot(world, true, Frames::default());
        // Between ticks, before any is due: 1000, once.
        assert_eq!(lot.idle_speed(), Ok(true));
        assert_eq!((lot.world.speed(), lot.world.globals[18]), (1000, 760));
        assert_eq!(lot.idle_speed(), Ok(false));
        // The player's speed set after it stands.
        assert_eq!(lot.set_speed(924), Ok(14));
        assert_eq!(lot.idle_speed(), Ok(false));
        assert_eq!((lot.world.speed(), lot.world.globals[18]), (924, 924));
        // A halted lot takes none.
        lot.halted = true;
        assert_eq!(lot.idle_speed(), Err(OrderError::Halted));
    }

    #[test]
    fn the_idle_loop_serves_and_ages_neighborhood_requests_after_each_update() {
        use sims_sim::{NeighborhoodRequest, NeighborhoodRequestKind, NeighborhoodRequestStatus};
        let request = |subject: i16| NeighborhoodRequest {
            object: 3,
            subject,
            answer: 0,
            kind: NeighborhoodRequestKind::Remake,
            status: NeighborhoodRequestStatus::Pending,
            age: 0,
        };
        let fresh = || {
            let mut world = World::empty();
            world.globals[16] = 760;
            world.globals[18] = -1;
            world.people.push(5);
            let mut lot = lot(world, true, Frames::default());
            lot.tuning = Some(tuning());
            lot
        };
        // A subject that names no person fails (0x42db7c, 0x46dc61), is
        // aged (0x46dbab), and asks for no auto-save.
        let mut lot = fresh();
        let hash = lot.world.hash();
        lot.world.neighborhood_requests.push(request(4));
        assert_eq!(lot.world.hash(), hash);
        lot.step().unwrap();
        assert_eq!(
            lot.world.neighborhood_requests,
            vec![NeighborhoodRequest {
                status: NeighborhoodRequestStatus::Failed,
                age: 1,
                ..request(4)
            }]
        );
        assert!(!lot.auto_save_requested());
        // After an update that showed a special effect the idle call
        // clears global 11 and returns before the pass (0x46da98, 0x46dacc).
        lot.world.globals[super::EFFECT_SHOWN] = 1;
        lot.step().unwrap();
        assert_eq!(lot.world.globals[super::EFFECT_SHOWN], 0);
        assert_eq!(lot.world.neighborhood_requests[0].age, 1);
        lot.step().unwrap();
        assert_eq!(lot.world.neighborhood_requests[0].age, 2);
        // Dropped at age 100, served or not.
        lot.world.neighborhood_requests[0].age = 99;
        lot.world.neighborhood_requests.push(request(-1));
        lot.step().unwrap();
        assert_eq!(lot.world.neighborhood_requests.len(), 1);
        assert_eq!(lot.world.neighborhood_requests[0].age, 1);

        // A person's request needs a service the port lacks: strict mode
        // halts the lot.
        let mut lot = fresh();
        lot.world.neighborhood_requests.push(request(5));
        let Err(StepError::Tick { tick: 1, error, .. }) = lot.step() else {
            panic!("the unported service should stop the tick");
        };
        assert!(error.contains("0x42db51"), "{error}");
        assert_eq!(lot.step().unwrap_err(), StepError::Halted);

        // Play mode fails the request and notes the trap.
        let mut lot = fresh();
        lot.world.neighborhood_requests.push(request(5));
        let update = lot.step_play().unwrap();
        assert_eq!(update.errors.len(), 1);
        assert_eq!(update.errors[0].object, 3);
        assert_eq!(
            lot.world.neighborhood_requests[0].status,
            NeighborhoodRequestStatus::Failed
        );
        assert!(!lot.auto_save_requested());
    }

    #[test]
    fn a_failed_tick_halts_the_lot() {
        // Truncated globals stop the lot update outside any object's tick.
        let mut world = World::empty();
        world.globals.truncate(15);
        let mut lot = lot(world, true, Frames::default());
        lot.tuning = Some(tuning());
        let Err(StepError::Tick { tick: 1, .. }) = lot.step() else {
            panic!("the tick should fail");
        };
        let failed = lot.world().hash_hex();
        for _ in 0..3 {
            assert_eq!(lot.step().unwrap_err(), StepError::Halted);
        }
        assert_eq!(lot.world().hash_hex(), failed);
        assert_eq!(lot.ticks(), 0);
    }

    #[test]
    fn the_view_rotation_is_an_input_taken_modulo_4() {
        let mut lot = lot(World::empty(), true, Frames::default());
        assert_eq!(lot.view_rotation(), 0);
        lot.set_view_rotation(3);
        assert_eq!(lot.view_rotation(), 3);
        lot.set_view_rotation(6);
        assert_eq!(lot.view_rotation(), 2);
        // The lot's state does not hold it.
        assert_eq!(lot.world().hash_hex(), World::empty().hash_hex());
    }

    #[test]
    fn play_mode_still_halts_on_a_failure_outside_an_objects_tick() {
        let mut world = World::empty();
        world.globals.truncate(15);
        let mut lot = lot(world, true, Frames::default());
        lot.tuning = Some(tuning());
        let Err(StepError::Tick {
            tick: 1,
            update: Some(update),
            ..
        }) = lot.step_play()
        else {
            panic!("the tick should fail, with what came before it");
        };
        // Nothing was caught or skipped before the clock failed.
        assert!(update.errors.is_empty() && update.frame_errors.is_empty());
        assert_eq!(lot.step_play().unwrap_err(), StepError::Halted);
        assert_eq!(lot.play, Play::default());
    }

    #[test]
    fn an_order_that_fails_changes_nothing_and_a_halted_lot_takes_none() {
        let mut lot = lot(World::empty(), true, Frames::default());
        let before = lot.world().hash_hex();
        assert!(matches!(
            lot.queue_interaction(1, 2, 3),
            Err(OrderError::Refused(_))
        ));
        assert_eq!(lot.world().hash_hex(), before);
        assert!(!lot.halted);
        lot.halted = true;
        assert_eq!(lot.queue_interaction(1, 2, 3), Err(OrderError::Halted));
        let mut unloaded = super::tests::lot(World::empty(), false, Frames::default());
        assert_eq!(
            unloaded.queue_interaction(1, 2, 3),
            Err(OrderError::Incomplete)
        );
    }

    #[test]
    fn missing_motive_constants_fail_only_a_step() {
        // The load does not need them; the step says so, changes nothing,
        // and does not halt (a later step fails the same way).
        let mut lot = lot(World::empty(), true, Frames::default());
        let before = lot.world().hash_hex();
        for _ in 0..2 {
            let Err(StepError::Tuning(error)) = lot.step() else {
                panic!("the step should want the motive constants");
            };
            assert!(error.contains("tuning table"), "{error}");
        }
        assert_eq!(lot.world().hash_hex(), before);
        assert!(!lot.halted);
    }

    #[test]
    fn an_incomplete_load_runs_no_tick() {
        let mut lot = lot(World::empty(), false, Frames::default());
        lot.tuning = Some(tuning());
        let before = lot.world().hash_hex();
        assert_eq!(lot.step().unwrap_err(), StepError::Incomplete);
        assert_eq!(lot.world().hash_hex(), before);
    }

    #[test]
    fn a_frame_list_reads_ticks_and_repeats() {
        let frames = Frames::parse("0,2,10+5").unwrap();
        let drawn: Vec<u32> = (0..=21).filter(|&t| frames.after(t)).collect();
        assert_eq!(drawn, [0, 2, 10, 15, 20]);
        let every = Frames::parse("3+").unwrap();
        let drawn: Vec<u32> = (0..=6).filter(|&t| every.after(t)).collect();
        assert_eq!(drawn, [3, 4, 5, 6]);
        assert_eq!(Frames::parse("none").unwrap().every, []);
        assert_eq!(Frames::parse("4+0"), None);
        assert_eq!(Frames::parse("x"), None);
        let default = Frames::default();
        let drawn: Vec<u32> = (0..=100).filter(|&t| default.after(t)).collect();
        assert_eq!(drawn, [0, 1, 2, 3, 33, 63, 93]);
        assert_eq!(Frames::parse("0,1,2,3,33+30"), Some(default));
    }

    #[test]
    fn a_frame_list_keeps_every_repeating_schedule() {
        let frames = Frames::parse("0+2,1+3").unwrap();
        let drawn: Vec<u32> = (0..=10).filter(|&t| frames.after(t)).collect();
        assert_eq!(drawn, [0, 1, 2, 4, 6, 7, 8, 10]);
    }

    #[test]
    fn restore_rejects_a_snapshot_with_a_different_floor_rotation_baseline() {
        let mut source = lot(World::empty(), true, Frames::default());
        source.floor_rotation = 0;
        source.set_view_rotation(1);
        let saved = source.save().unwrap();
        let bytes = saved.encode();

        // A lot loaded with a different saved HOUS 0 floor rotation rejects
        // the snapshot even when the loaded world hash matches.
        let mut mismatched = lot(World::empty(), true, Frames::default());
        mismatched.floor_rotation = 1;
        assert_eq!(
            mismatched.restore(super::save::Saved::decode(&bytes).unwrap()),
            Err(super::save::SaveError::OtherLoad)
        );

        // A lot with the matching floor rotation restores cleanly, keeping
        // the snapshot's view_rotation and its own floor_rotation.
        let mut matching = lot(World::empty(), true, Frames::default());
        matching.floor_rotation = 0;
        matching
            .restore(super::save::Saved::decode(&bytes).unwrap())
            .unwrap();
        assert_eq!(matching.floor_rotation(), 0);
        assert_eq!(matching.view_rotation(), 1);
    }

    #[test]
    fn a_dialog_tick_replays_with_its_frozen_view_even_when_the_view_affects_the_tick() {
        use sims_formats::behavior::{Behavior, Instruction};
        use sims_formats::saved_objects::{Frame, Interaction, Person, Slot};
        use sims_sim::Object;

        const GUID: u32 = 0x1111;
        const SIM_GUID: u32 = 0x2222;
        let mut def = [0i16; crate::DEFINITION_WORDS];
        def[9] = 4; // non-person object
        def[14] = GUID as u16 as i16;
        def[15] = (GUID >> 16) as u16 as i16;

        // Node 0: Generic Sims Call 12 (tile_depth: reads view_rotation into temp 0).
        // Node 1: two-button Dialog (yields and asks the player on tick 1).
        // Node 2: Generic Sims Call 12 again on tick 2 (reads the moved view_rotation).
        let behavior = Behavior {
            format: 0x8002,
            kind: 0,
            args: 0,
            locals: 0,
            revision: 0,
            instructions: vec![
                Instruction {
                    opcode: 1,
                    on_true: 1,
                    on_false: 253,
                    operands: [12, 0, 0, 0, 0, 0, 0, 0],
                },
                Instruction {
                    opcode: 36,
                    on_true: 2,
                    on_false: 2,
                    operands: [0, 0, 0, 0, 0, 1, 0, 0],
                },
                Instruction {
                    opcode: 1,
                    on_true: 3,
                    on_false: 253,
                    operands: [12, 0, 0, 0, 0, 0, 0, 0],
                },
                Instruction {
                    opcode: 0,
                    on_true: 3,
                    on_false: 253,
                    operands: [0; 8],
                },
            ],
        };
        let mut library = crate::Library::default();
        library.definitions.insert(128, def);
        library.definition_order.push(128);
        library.behaviors.insert(4096, behavior);

        let interaction = Interaction {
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
        world.globals[3] = 2;
        world.order = vec![1, 2];
        world.people = vec![2];
        world.types.insert(1, GUID);
        world.types.insert(2, SIM_GUID);
        world.objects.insert(
            1,
            Object {
                id: 1,
                guid: GUID,
                footprint: [0; 4],
                position: [10 << 4, 20 << 4, 0],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: [0; 8].into(),
                data: vec![0; 72],
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: vec![Frame {
                    stack_object: 1,
                    tree: 4096,
                    node: 0,
                    parameters: [1, 0, 0, 0].into(),
                    locals: Default::default(),
                    primitive_state: 0,
                    code_owner_type: 1,
                }],
                relationship_flag: -1,
                relationships: Vec::new(),
                slots: vec![Slot {
                    unknown: 0,
                    object: 0,
                }],
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: None,
                registry_word: Some((1 << 16) | 0xffff),
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            },
        );
        world.objects.insert(
            2,
            Object {
                id: 2,
                guid: SIM_GUID,
                footprint: [0; 4],
                position: [0; 3],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: [0; 8].into(),
                data: vec![0; 72],
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: Vec::new(),
                relationship_flag: -1,
                relationships: Vec::new(),
                slots: vec![Slot {
                    unknown: 0,
                    object: 0,
                }],
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: Some(Box::new(Person {
                    animation_events: 0,
                    engaged: 0,
                    appearance: Default::default(),
                    accessories: Vec::new(),
                    animations: Default::default(),
                    routing_state: 0,
                    floats: [0.0; 9],
                    previous_motives: [0.0; 16],
                    motives: [0.0; 16],
                    data: vec![0; 256],
                    routing_frames: 0,
                    active: interaction.clone(),
                    last: interaction,
                    queue: Vec::new(),
                    object_uses: Vec::new(),
                    motive_deltas: Vec::new(),
                })),
                registry_word: None,
                last_result: false,
                removal_skips_resets: false,
                selected: true,
            },
        );
        let make_lot = || {
            let mut l = lot(world.clone(), true, Frames::parse("none").unwrap());
            l.tuning = Some(tuning());
            l.program.labels_hold_no_token = true;
            l.program.libraries.insert(0, crate::Library::default());
            l.program.libraries.insert(1, library.clone());
            l.program.semi_globals.insert(1, None);
            let cat = std::sync::Arc::make_mut(&mut l.catalog);
            cat.objects.push(sims_content::Object {
                guid: GUID,
                resource: 1,
                chunk: 128,
                kind: 4,
                master: 0,
            });
            cat.by_guid.insert(GUID, 0);
            cat.semi_globals.insert(1, None);
            l
        };

        let mut asked = make_lot();
        asked.wait_for_answers();
        asked.set_view_rotation(0);
        asked.set_view_centre(Some([10, 12]));
        // Tick 1 pauses on the dialog and freezes (0, Some([10, 12])).
        assert_eq!(asked.step().unwrap_err(), StepError::Asking { tick: 1 });
        // Moving the camera while waiting updates the live view, not the frozen replay view.
        asked.set_view_rotation(2);
        asked.set_view_centre(Some([40, 42]));
        asked.answer(2).unwrap();
        let bytes = asked.save().unwrap().encode();

        let mut restored = make_lot();
        restored.wait_for_answers();
        restored
            .restore(super::save::Saved::decode(&bytes).unwrap())
            .unwrap();
        assert_eq!(restored.view_rotation(), 2);
        assert_eq!(restored.view_centre(), Some([40, 42]));
        // Replaying tick 1 must use rotation 0: -(10 + 20) = -30, not rotation 2: -(53 + 43) = -96.
        restored.step().unwrap();
        assert_eq!(restored.world().objects[&1].temps[0], -30);
        // After the dialog tick finishes, tick 2 uses the moved rotation 2: -(53 + 43) = -96.
        restored.step().unwrap();
        assert_eq!(restored.world().objects[&1].temps[0], -96);
    }

    /// Steps `lot` once, with the snapshot an interactive tick kept before
    /// [`super::Rollback`] when `full_clone` is set.
    fn step_with(lot: &mut Lot, full_clone: bool, play: bool) -> Result<super::Update, StepError> {
        FULL_CLONE_ROLLBACK.with(|flag| flag.set(full_clone));
        let result = if play { lot.step_play() } else { lot.step() };
        FULL_CLONE_ROLLBACK.with(|flag| flag.set(false));
        result
    }

    /// Everything a step leaves in a lot that the next step, a save, the
    /// interface or a dialog reads, as text: the world field for field
    /// (`deep`, `Debug`) or by hash, the tick count, play mode, the answers
    /// and special-panel responses still queued, the frozen replay view,
    /// the dialog or special panel waited on (with its partway world), the
    /// co-op context, and the save.
    fn lot_state(lot: &Lot, deep: bool) -> String {
        let world = |w: &World| {
            if deep { format!("{w:?}") } else { w.hash_hex() }
        };
        // FNV-1a, to keep a real lot's save short in the text.
        let digest = |bytes: &[u8]| {
            bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
                (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
            })
        };
        let asking = lot
            .asking
            .as_ref()
            .map(|a| format!("{:?} {}", a.shown, world(&a.world)));
        let asking_special_panel = lot
            .asking_special_panel
            .as_ref()
            .map(|a| format!("{:?} {}", a.shown, world(&a.world)));
        let saved = lot.save().map(|saved| {
            let bytes = saved.encode();
            if deep {
                format!("{bytes:?}")
            } else {
                format!("{} bytes, {:016x}", bytes.len(), digest(&bytes))
            }
        });
        format!(
            "world={}\nticks={} halted={} answered={}\nplay={:?}\nplayer={:?}\n\
             special_panels={:?}\nresponses={:?}\nreplay_view={:?}\nlast_dialog_text={:?}\n\
             character_names={:?}\ncoop={:?}\nasking={asking:?}\n\
             asking_special_panel={asking_special_panel:?}\nsaved={saved:?}",
            world(&lot.world),
            lot.ticks,
            lot.halted,
            lot.answered,
            lot.play,
            lot.player,
            lot.special_panels,
            lot.special_panel_responses,
            lot.replay_view,
            lot.last_dialog_text,
            lot.character_names,
            lot.coop,
        )
    }

    /// Steps `full` with the full-clone snapshot and `kept` with
    /// [`super::Rollback`] and checks the two steps and the two lots agree.
    fn step_both(
        full: &mut Lot,
        kept: &mut Lot,
        play: bool,
        deep: bool,
    ) -> Result<super::Update, StepError> {
        let a = step_with(full, true, play);
        let b = step_with(kept, false, play);
        assert_eq!(a, b, "the steps differ");
        let (sa, sb) = (lot_state(full, deep), lot_state(kept, deep));
        if sa != sb {
            let line = sa
                .lines()
                .zip(sb.lines())
                .find(|(x, y)| x != y)
                .map(|(x, y)| format!("full:  {x:.400}\nkept:  {y:.400}"));
            panic!("the lots differ after tick {}:\n{line:?}", full.ticks);
        }
        b
    }

    /// An object with no code whose countdown runs: the scheduler only
    /// counts it down, which [`super::Rollback`] does without copying it.
    fn sleeper(id: u16, countdown: i16) -> sims_sim::Object {
        sims_sim::Object {
            id,
            guid: 0x7777,
            footprint: [0; 4],
            position: [i32::from(id) << 4, 3 << 4, 0],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [i16::try_from(id).unwrap(); 8].into(),
            data: vec![0; 72],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: Some((1 << 16) | i32::from(countdown as u16)),
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        }
    }

    /// A lot whose object 5 changes itself (Generic Sims Call 12 writes its
    /// temp 0 from the view rotation), shows `dialogs` two-button dialogs,
    /// changes itself again and sleeps, around sleeping objects counted down
    /// before it (1, 3, 4), after it (7, 8) and on a second page (70, 130),
    /// next to a Sim (2).
    fn rollback_fixture(dialogs: usize, panels: bool) -> Lot {
        use sims_formats::behavior::{Behavior, Instruction};
        use sims_formats::saved_objects::{Frame, Interaction, Person, Slot};
        use sims_sim::Object;

        const GUID: u32 = 0x1111;
        const SIM_GUID: u32 = 0x2222;
        let mut def = [0i16; crate::DEFINITION_WORDS];
        def[9] = 4;
        def[14] = GUID as u16 as i16;
        def[15] = (GUID >> 16) as u16 as i16;
        let sims_call = |next: u8| Instruction {
            opcode: 1,
            on_true: next,
            on_false: 253,
            operands: [12, 0, 0, 0, 0, 0, 0, 0],
        };
        let dialog = |kind: u8, next: u8| Instruction {
            opcode: 36,
            on_true: next,
            on_false: next,
            operands: [0, 0, 0, 0, 0, kind, 0, 0],
        };
        let mut instructions = vec![sims_call(1)];
        if panels {
            // An inline special panel of kind 12 first.
            instructions.push(dialog(12, 2));
        }
        for _ in 0..dialogs {
            let next = u8::try_from(instructions.len() + 1).unwrap();
            instructions.push(dialog(1, next));
        }
        let after = u8::try_from(instructions.len()).unwrap();
        instructions.push(sims_call(after + 1));
        instructions.push(Instruction {
            opcode: 0,
            on_true: after + 1,
            on_false: 253,
            operands: [0; 8],
        });
        let mut library = crate::LibraryData::default();
        library.definitions.insert(128, def);
        library.definition_order.push(128);
        library.behaviors.insert(
            4096,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 0,
                locals: 0,
                revision: 0,
                instructions,
            },
        );
        // Object 9: a lot picker (special panel kind 13), then
        // sleep.
        library.behaviors.insert(
            4097,
            Behavior {
                format: 0x8002,
                kind: 0,
                args: 0,
                locals: 0,
                revision: 0,
                instructions: vec![
                    dialog(13, 1),
                    Instruction {
                        opcode: 0,
                        on_true: 1,
                        on_false: 253,
                        operands: [0; 8],
                    },
                ],
            },
        );
        let library = crate::Library::from(library);
        let interaction = Interaction {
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
        world.globals[3] = 2;
        world.order = vec![1, 2, 3, 4, 5, 7, 8, 70, 130];
        world.people = vec![2];
        world.types.insert(1, GUID);
        world.types.insert(2, SIM_GUID);
        for (id, countdown) in [
            (1, 400),
            (3, 200),
            (4, 900),
            (7, 100),
            (8, 600),
            (70, 300),
            (130, 800),
        ] {
            world.objects.insert(id, sleeper(id, countdown));
        }
        if panels {
            let mut picker = sleeper(9, 0);
            picker.guid = GUID;
            picker.registry_word = Some((1 << 16) | 0xffff);
            picker.stack.push(Frame {
                stack_object: 9,
                tree: 4097,
                node: 0,
                parameters: [1000, 0, 0, 0].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 1,
            });
            world.objects.insert(9, picker);
            world.order.push(9);
        }
        world.objects.insert(
            5,
            Object {
                id: 5,
                guid: GUID,
                footprint: [0; 4],
                position: [10 << 4, 20 << 4, 0],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: [0; 8].into(),
                data: vec![0; 72],
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: vec![Frame {
                    stack_object: 5,
                    tree: 4096,
                    node: 0,
                    // The closing Sleep's tick count: object 5 is counted
                    // down from then on as well.
                    parameters: [1000, 0, 0, 0].into(),
                    locals: Default::default(),
                    primitive_state: 0,
                    code_owner_type: 1,
                }],
                relationship_flag: -1,
                relationships: Vec::new(),
                slots: vec![Slot {
                    unknown: 0,
                    object: 0,
                }],
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: None,
                registry_word: Some((1 << 16) | 0xffff),
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            },
        );
        world.objects.insert(
            2,
            Object {
                id: 2,
                guid: SIM_GUID,
                footprint: [0; 4],
                position: [0; 3],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: [0; 8].into(),
                data: vec![0; 72],
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: Vec::new(),
                relationship_flag: -1,
                relationships: Vec::new(),
                slots: vec![Slot {
                    unknown: 0,
                    object: 0,
                }],
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: Some(Box::new(Person {
                    animation_events: 0,
                    engaged: 0,
                    appearance: Default::default(),
                    accessories: Vec::new(),
                    animations: Default::default(),
                    routing_state: 0,
                    floats: [0.0; 9],
                    previous_motives: [0.0; 16],
                    motives: [0.0; 16],
                    data: vec![0; 256],
                    routing_frames: 0,
                    active: interaction.clone(),
                    last: interaction,
                    queue: Vec::new(),
                    object_uses: Vec::new(),
                    motive_deltas: Vec::new(),
                })),
                registry_word: None,
                last_result: false,
                removal_skips_resets: false,
                selected: true,
            },
        );
        let mut l = lot(world, true, Frames::parse("none").unwrap());
        l.tuning = Some(tuning());
        l.program.labels_hold_no_token = true;
        l.program.libraries.insert(0, crate::Library::default());
        l.program.libraries.insert(1, library);
        l.program.semi_globals.insert(1, None);
        let cat = std::sync::Arc::make_mut(&mut l.catalog);
        cat.objects.push(sims_content::Object {
            guid: GUID,
            resource: 1,
            chunk: 128,
            kind: 4,
            master: 0,
        });
        cat.by_guid.insert(GUID, 0);
        cat.semi_globals.insert(1, None);
        l.fast = crate::program::ProgramFast::build(&l.program, &l.catalog);
        l.wait_for_answers();
        l.set_view_rotation(1);
        l.set_view_centre(Some([10, 12]));
        l
    }

    /// An interactive tick that stops at a dialog or special panel goes back
    /// to exactly the lot it started from with [`super::Rollback`], as it did
    /// with a full world clone: the same step results, worlds field for field
    /// (the counted-down objects' registry words included), partway worlds,
    /// replay views, queued answers and responses and saves, through an
    /// inline book, two dialogs and a lot picker in one tick, a camera moved
    /// while a dialog waits, a save made while asking and restored, and the
    /// ticks after.
    #[test]
    fn an_interactive_tick_goes_back_as_a_full_world_clone_did() {
        for play in [false, true] {
            for (dialogs, panels) in [(1, false), (2, false), (1, true), (2, true)] {
                let mut full = rollback_fixture(dialogs, panels);
                let mut kept = rollback_fixture(dialogs, panels);
                let (mut waits, mut pickers) = (0, 0);
                for step in 0..12 {
                    match step_both(&mut full, &mut kept, play, true) {
                        Ok(_) => {}
                        Err(StepError::Asking { .. }) => {
                            waits += 1;
                            // The camera moves while the dialog waits; the
                            // replay must keep the frozen view.
                            full.set_view_rotation(3);
                            kept.set_view_rotation(3);
                            if let Some(panel) = kept.asking_special_panel() {
                                let response = match panel.shown.request {
                                    crate::SpecialPanelRequest::MagicTownLotPicker { .. } => {
                                        pickers += 1;
                                        crate::SpecialPanelResponse::Lot(Some(93))
                                    }
                                    _ => crate::SpecialPanelResponse::Dismissed,
                                };
                                assert_eq!(
                                    full.answer_special_panel(response.clone()),
                                    kept.answer_special_panel(response)
                                );
                            } else {
                                assert_eq!(full.answer(2), kept.answer(2));
                            }
                            if waits == 1 {
                                // Save while asking, restore into fresh lots.
                                let bytes = kept.save().unwrap().encode();
                                assert_eq!(bytes, full.save().unwrap().encode());
                                full = rollback_fixture(dialogs, panels);
                                kept = rollback_fixture(dialogs, panels);
                                for lot in [&mut full, &mut kept] {
                                    lot.restore(super::save::Saved::decode(&bytes).unwrap())
                                        .unwrap();
                                }
                            }
                        }
                        Err(error) => panic!("step {step} (play={play}): {error}"),
                    }
                }
                let expected = dialogs + if panels { 2 } else { 0 };
                assert_eq!(
                    waits, expected,
                    "play={play} dialogs={dialogs} panels={panels}"
                );
                // The sleepers were counted down once per tick run, not per
                // replay.
                let ran = i16::try_from(kept.ticks()).unwrap();
                assert_eq!(ran, 12 - i16::try_from(expected).unwrap());
                assert_eq!(
                    pickers,
                    usize::from(panels),
                    "play={play} dialogs={dialogs}"
                );
                assert_eq!(kept.world.objects[&4].countdown(), Some(900 - ran));
                assert_eq!(kept.world.objects[&130].countdown(), Some(800 - ran));
            }
        }
    }

    /// [`super::Rollback`] notes a counted-down object's old registry word
    /// only while the snapshot still shares the object, and putting the words
    /// back newest first leaves the snapshot's objects as the tick found them.
    #[test]
    fn a_rollback_puts_back_the_registry_words_of_the_objects_it_counted_down() {
        let mut world = World::empty();
        for (id, countdown) in [(1, 5), (2, 7), (5000, 9)] {
            world.objects.insert(id, sleeper(id, countdown));
        }
        let before = format!("{:?}", world.objects);
        let mut snapshot = world.clone();
        let mut rollback = super::Rollback::take(&mut snapshot);
        assert!(snapshot.objects.is_empty());
        // Object 1 twice (shared both times), object 2 after a copy, and an
        // overflow object.
        rollback.count_down(&mut world, 1, 5);
        rollback.count_down(&mut world, 1, 4);
        world.objects.get_mut(&2).unwrap().temps[0] = 99;
        rollback.count_down(&mut world, 2, 7);
        rollback.count_down(&mut world, 5000, 9);
        assert_eq!(
            rollback.registry_words,
            [(1, Some((1 << 16) | 5)), (1, Some((1 << 16) | 4))]
        );
        assert_eq!(world.objects[&1].countdown(), Some(3));
        assert_eq!(world.objects[&2].countdown(), Some(6));
        assert_eq!(world.objects[&5000].countdown(), Some(8));
        rollback.restore(&mut snapshot);
        assert_eq!(format!("{:?}", snapshot.objects), before);
        assert_eq!(snapshot.hash(), {
            let mut fresh = World::empty();
            for (id, countdown) in [(1, 5), (2, 7), (5000, 9)] {
                fresh.objects.insert(id, sleeper(id, countdown));
            }
            fresh.hash()
        });
    }

    /// An object counted down, then deleted and its ID taken by a new object
    /// within the tick: the rollback gives the snapshot the old object as
    /// the tick found it, and leaves the partway world the new one.
    #[test]
    fn a_rollback_puts_back_an_object_whose_id_was_reused_in_the_tick() {
        let mut world = World::empty();
        for (id, countdown) in [(1, 5), (2, 7)] {
            world.objects.insert(id, sleeper(id, countdown));
        }
        let before = format!("{:?}", world.objects);
        let mut snapshot = world.clone();
        let mut rollback = super::Rollback::take(&mut snapshot);
        rollback.count_down(&mut world, 1, 5);
        rollback.count_down(&mut world, 1, 4);
        world.objects.remove(&1);
        let mut replacement = sleeper(1, 50);
        replacement.temps[0] = 77;
        world.objects.insert(1, replacement);
        // The new object is not the snapshot's: counted down, it is not noted.
        rollback.count_down(&mut world, 1, 50);
        assert_eq!(rollback.registry_words.len(), 2);
        let partway = format!("{:?}", world.objects);
        rollback.restore(&mut snapshot);
        assert_eq!(format!("{:?}", snapshot.objects), before);
        assert_eq!(snapshot.objects[&1].countdown(), Some(5));
        assert_eq!(snapshot.objects[&1].temps[0], 1);
        assert_eq!(format!("{:?}", world.objects), partway);
        assert_eq!(world.objects[&1].countdown(), Some(49));
        assert_eq!(world.objects[&1].temps[0], 77);
    }

    /// The real lots: lot 5 and the busy community lot played
    /// interactively, every tick checked against a full-clone snapshot.
    /// Needs `SIMS_INSTALL`.
    #[test]
    fn real_lots_step_interactively_as_with_a_full_world_clone() {
        let Some(root) = std::env::var_os("SIMS_INSTALL").map(std::path::PathBuf::from) else {
            eprintln!("SIMS_INSTALL not set; skipping");
            return;
        };
        for (file, view, play, ticks) in [
            ("UserData/Houses/House05.iff", Some([32, 32]), false, 1300),
            ("UserData/Houses/House05.iff", Some([32, 32]), true, 3000),
            ("UserData/Houses/House21.iff", None, true, 600),
        ] {
            let house = root.join(file);
            let load = || {
                let mut lot = Lot::load_viewed(&root, &house, &[], Frames::default(), view)
                    .unwrap_or_else(|e| panic!("{file}: {e}"));
                lot.wait_for_answers();
                lot
            };
            let (mut full, mut kept) = (load(), load());
            let mut waits = 0;
            while kept.ticks() < ticks {
                // Field for field now and then, by hash and save digest
                // otherwise.
                let deep = kept.ticks() % 1000 == 0;
                match step_both(&mut full, &mut kept, play, deep) {
                    Ok(_) => {}
                    Err(StepError::Asking { .. }) => {
                        waits += 1;
                        assert_eq!(
                            lot_state(&full, true),
                            lot_state(&kept, true),
                            "{file} waiting"
                        );
                        if let Some(asking) = kept.asking() {
                            let choice = *asking.shown.answers.last().unwrap_or(&2);
                            assert_eq!(full.answer(choice), kept.answer(choice));
                        } else {
                            use crate::{SpecialPanelRequest as Request, SpecialPanelResponse};
                            let request = &kept.asking_special_panel().unwrap().shown.request;
                            let response = match request {
                                Request::CallNeighbor { .. } => {
                                    SpecialPanelResponse::Neighbor(None)
                                }
                                Request::DowntownLotPicker
                                | Request::VacationLotPicker { .. }
                                | Request::OldTownLotPicker { .. }
                                | Request::StudioTownLotPicker { .. }
                                | Request::MagicTownLotPicker { .. } => {
                                    SpecialPanelResponse::Lot(None)
                                }
                                Request::WardrobeShop { .. }
                                | Request::CharmTransform { .. }
                                | Request::PetPicker { .. } => SpecialPanelResponse::Selection {
                                    accepted: false,
                                    index: 0,
                                },
                                Request::SpellBook { .. } | Request::CookBook { .. } => {
                                    SpecialPanelResponse::Dismissed
                                }
                            };
                            assert_eq!(
                                full.answer_special_panel(response.clone()),
                                kept.answer_special_panel(response)
                            );
                        }
                    }
                    Err(error) => panic!("{file} at tick {}: {error}", kept.ticks()),
                }
            }
            eprintln!("{file} (play={play}): {ticks} ticks, {waits} waits agree");
        }
    }

    #[test]
    fn a_dialog_tick_replays_with_its_frozen_view_centre_across_save_and_restore() {
        use sims_content::{Profile, Skeleton};
        use sims_formats::behavior::{Behavior, Instruction};
        use sims_formats::execution::ObjectFunction;
        use sims_formats::lot::Array;
        use sims_formats::saved_objects::{Frame, Interaction, Person, Slot};
        use sims_formats::tuning::{Constant, Constants};
        use sims_sim::Object;
        use sims_sim::neighbors::Neighbor;

        const LAMP_GUID: u32 = 0x1111;
        const SIM_GUID: u32 = 0x2222;
        const PERSON_A: u32 = 0x3333_0001;
        const PERSON_B: u32 = 0x3333_0002;

        let array = |stride: usize, fill: u8| Array {
            width: 64,
            height: 64,
            stride,
            encoding: 0,
            data: vec![fill; 64 * 64 * stride],
        };
        let assign = |left_scope: u8, left: i16, right_scope: u8, right: i16, next: u8| {
            let [l0, l1] = left.to_le_bytes();
            let [r0, r1] = right.to_le_bytes();
            Instruction {
                opcode: 2,
                on_true: next,
                on_false: next,
                operands: [l0, l1, r0, r1, 0, 5, left_scope, right_scope],
            }
        };
        let person_def = |guid: u32| {
            let mut def = [0i16; crate::DEFINITION_WORDS];
            def[9] = 2;
            def[14] = guid as u16 as i16;
            def[15] = (guid >> 16) as u16 as i16;
            def
        };
        let mut lamp_def = [0i16; crate::DEFINITION_WORDS];
        lamp_def[9] = 4;
        lamp_def[14] = LAMP_GUID as u16 as i16;
        lamp_def[15] = (LAMP_GUID >> 16) as u16 as i16;

        // Object 1's script:
        // Node 0..1: show two-button dialog with neighbor 1's portrait (PERSON_A).
        // Node 2..3: on the next tick, show two-button dialog with neighbor 2's portrait (PERSON_B).
        let lamp_bhav = Behavior {
            format: 0x8002,
            kind: 0,
            args: 0,
            locals: 0,
            revision: 0,
            instructions: vec![
                assign(10, 0, 7, 1, 1), // Stack Object := 1 (neighbor 1 = PERSON_A)
                Instruction {
                    opcode: 36,
                    on_true: 2,
                    on_false: 2,
                    operands: [0, 0, 0, 0, 0, 1, 0, 2 << 1],
                },
                assign(10, 0, 7, 2, 3), // Stack Object := 2 (neighbor 2 = PERSON_B)
                Instruction {
                    opcode: 36,
                    on_true: 4,
                    on_false: 4,
                    operands: [0, 0, 0, 0, 0, 1, 0, 2 << 1],
                },
                Instruction {
                    opcode: 0,
                    on_true: 4,
                    on_false: 253,
                    operands: [0; 8],
                },
            ],
        };
        // Person Init: allow ground level (data[4] = 1) and no-floor placement (data[42] = 2).
        let person_init = Behavior {
            format: 0x8002,
            kind: 0,
            args: 0,
            locals: 0,
            revision: 0,
            instructions: vec![assign(3, 4, 7, 1, 1), assign(3, 42, 7, 2, 254)],
        };

        let mut global = crate::Library::default();
        for id in [1, 5, 6] {
            global.tuning.insert(
                id,
                Constants {
                    version: 0,
                    entries: Vec::<Constant>::new(),
                },
            );
        }
        for id in [502, 504] {
            global
                .strings
                .insert(id, vec!["(-100;1)(100;1)".to_owned(); 7]);
        }

        let mut lamp_lib = crate::Library::default();
        lamp_lib.definitions.insert(128, lamp_def);
        lamp_lib.definition_order.push(128);
        lamp_lib.behaviors.insert(4096, lamp_bhav);

        let make_person_lib = |guid: u32| {
            let mut lib = crate::Library::from(crate::LibraryData {
                writable: true,
                ..Default::default()
            });
            lib.definitions.insert(128, person_def(guid));
            lib.definition_order.push(128);
            lib.behaviors.insert(4096, person_init.clone());
            lib.behaviors.insert(
                4097,
                Behavior {
                    format: 0x8002,
                    kind: 0,
                    args: 1,
                    locals: 0,
                    revision: 0,
                    instructions: vec![
                        assign(9, 0, 7, 10, 1),
                        Instruction {
                            opcode: 0,
                            on_true: 0,
                            on_false: 253,
                            operands: [0; 8],
                        },
                    ],
                },
            );
            lib.callbacks.insert(
                128,
                vec![
                    ObjectFunction {
                        condition: 0,
                        action: 4096,
                    },
                    ObjectFunction {
                        condition: 0,
                        action: 4097,
                    },
                ],
            );
            lib
        };

        let interaction = Interaction {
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
        world.size = 6;
        world.globals[3] = 2;
        world.globals[9] = 1;
        world.families.push(sims_sim::neighbors::Family {
            id: 1,
            house: 0,
            members: vec![SIM_GUID],
            friends: 0,
            stale: false,
        });
        world.indicators = [1, 2];
        world.order = vec![1, 2];
        world.people = vec![2];
        world.types.insert(1, LAMP_GUID);
        world.types.insert(2, SIM_GUID);
        world.types.insert(3, PERSON_A);
        world.types.insert(4, PERSON_B);
        world.arrays.insert(0, array(4, 0));
        for (floors, walls, flags) in [(1, 2, 8), (101, 102, 108)] {
            world.arrays.insert(floors, array(2, 0));
            world.arrays.insert(walls, array(14, 0));
            world.arrays.insert(flags, array(1, 0));
        }
        world.arrays.insert(3, array(2, 0));
        world.arrays.insert(103, array(2, 0));
        world.arrays.insert(9, array(1, 0xff));
        world.arrays.insert(10, array(1, 0xff));
        // Room 1 everywhere, except tile (2, 2) is isolated in room 9 and occupied by object 1.
        // Searching from [1, 1] succeeds in room 1; searching from [2, 2] finds no tile in room 9.
        world.rooms.map[0] = vec![1; 64 * 64];
        world.rooms.map[1] = vec![1024; 64 * 64];
        world.rooms.map[0][2 * 64 + 2] = 9;
        let grid = &mut world.arrays.get_mut(&3).unwrap().data;
        grid[(2 * 64 + 2) * 2..(2 * 64 + 2) * 2 + 2].copy_from_slice(&1i16.to_le_bytes());

        world.neighbors.slots = vec![
            Some(Neighbor {
                id: 1,
                guid: PERSON_A,
                revision: 7,
                data: vec![12; 256],
                relationships: Vec::new(),
                friends: 0,
                stale: false,
            }),
            Some(Neighbor {
                id: 2,
                guid: PERSON_B,
                revision: 7,
                data: vec![12; 256],
                relationships: Vec::new(),
                friends: 0,
                stale: false,
            }),
        ];
        world.objects.insert(
            1,
            Object {
                id: 1,
                guid: LAMP_GUID,
                footprint: [0; 4],
                position: [2 << 4, 2 << 4, 0],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: [0; 8].into(),
                data: vec![0; 72],
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: vec![Frame {
                    stack_object: 1,
                    tree: 4096,
                    node: 0,
                    parameters: [1, 0, 0, 0].into(),
                    locals: Default::default(),
                    primitive_state: 0,
                    code_owner_type: 1,
                }],
                relationship_flag: -1,
                relationships: Vec::new(),
                slots: vec![Slot {
                    unknown: 0,
                    object: 0,
                }],
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: None,
                registry_word: Some((1 << 16) | 0xffff),
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            },
        );
        world.objects.insert(
            2,
            Object {
                id: 2,
                guid: SIM_GUID,
                footprint: [0; 4],
                position: [0; 3],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: [0; 8].into(),
                data: vec![0; 72],
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: Vec::new(),
                relationship_flag: -1,
                relationships: Vec::new(),
                slots: vec![Slot {
                    unknown: 0,
                    object: 0,
                }],
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: Some(Box::new(Person {
                    animation_events: 0,
                    engaged: 0,
                    appearance: Default::default(),
                    accessories: Vec::new(),
                    animations: Default::default(),
                    routing_state: 0,
                    floats: [0.0; 9],
                    previous_motives: [0.0; 16],
                    motives: [0.0; 16],
                    data: vec![0; 256],
                    routing_frames: 0,
                    active: interaction.clone(),
                    last: interaction,
                    queue: Vec::new(),
                    object_uses: Vec::new(),
                    motive_deltas: Vec::new(),
                })),
                registry_word: None,
                last_result: false,
                removal_skips_resets: false,
                selected: true,
            },
        );

        let make_lot = || {
            let mut l = lot(world.clone(), true, Frames::parse("none").unwrap());
            l.tuning = Some(tuning());
            l.program.labels_hold_no_token = true;
            l.program.libraries.insert(0, global.clone());
            l.program.libraries.insert(1, lamp_lib.clone());
            l.program.libraries.insert(2, make_person_lib(PERSON_A));
            l.program.libraries.insert(3, make_person_lib(PERSON_B));
            let cat = std::sync::Arc::make_mut(&mut l.catalog);
            for res in [1, 2, 3] {
                l.program.semi_globals.insert(res, None);
                cat.semi_globals.insert(res, None);
            }
            for (idx, (guid, res, kind)) in [(LAMP_GUID, 1, 4), (PERSON_A, 2, 2), (PERSON_B, 3, 2)]
                .into_iter()
                .enumerate()
            {
                cat.objects.push(sims_content::Object {
                    guid,
                    resource: res,
                    chunk: 128,
                    kind,
                    master: 0,
                });
                cat.by_guid.insert(guid, idx);
            }
            for (guid, name) in [(PERSON_A, "person_a"), (PERSON_B, "person_b")] {
                l.program.people.skeletons.insert(
                    guid,
                    Skeleton {
                        name: name.into(),
                        file: format!("{name}.bcf"),
                        place: 0,
                        scales: vec![vec![1]],
                        bones: Vec::new(),
                    },
                );
                l.program.people.profiles.insert(
                    guid,
                    Profile {
                        gender: None,
                        age: None,
                        skin: None,
                        tones: Vec::new(),
                        rig: Default::default(),
                        body: None,
                        head: None,
                        suit_rows: Default::default(),
                    },
                );
            }
            l
        };

        let mut asked = make_lot();
        asked.wait_for_answers();
        asked.set_view_rotation(0);
        // Start with [1, 1] (free room 1): PERSON_A's portrait search succeeds and
        // tick 1 pauses on the dialog, freezing replay_view = Some((0, Some([1, 1]))).
        asked.set_view_centre(Some([1, 1]));
        assert_eq!(asked.step().unwrap_err(), StepError::Asking { tick: 1 });

        // Move the camera to [2, 2] (blocked room 9) while the dialog waits, then
        // answer and round-trip through save/restore.
        asked.set_view_centre(Some([2, 2]));
        asked.answer(2).unwrap();
        let bytes = asked.save().unwrap().encode();

        let mut restored = make_lot();
        restored.wait_for_answers();
        restored
            .restore(super::save::Saved::decode(&bytes).unwrap())
            .unwrap();
        assert_eq!(restored.view_centre(), Some([2, 2]));
        // Tick 1 replay MUST use frozen [1, 1] so PERSON_A's portrait succeeds
        // (using the moved [2, 2] would hit the no-tile trap).
        restored.step().unwrap();
        assert!(restored.world().portraits.contains(&PERSON_A));
        assert!(restored.world().saved_portraits.contains(&PERSON_A));

        // Tick 2 runs after replay_view is cleared, so PERSON_B's portrait search
        // MUST use the moved live [2, 2], find no tile, remove unput (`0x4e9706`)
        // without caching or saving PERSON_B, and pause on tick 2's dialog.
        assert_eq!(restored.step().unwrap_err(), StepError::Asking { tick: 2 });
        restored.answer(2).unwrap();
        restored.step().unwrap();
        assert!(!restored.world().portraits.contains(&PERSON_B));
        assert!(!restored.world().saved_portraits.contains(&PERSON_B));
    }

    #[test]
    fn synthetic_cheats_add_funds_set_hour_and_move_objects_flag() {
        let mut world = World::empty();
        world.globals[13] = 1000;
        world.globals[14] = 0;
        world.budget.funds = 1000;
        world.globals[0] = 8;
        world.globals[4] = 0;
        world.globals[5] = 42;
        world.globals[6] = 17;
        world.rooms.pending = 0;
        let mut lot = lot(world, true, Frames::default());

        // move_objects defaults to false and toggles cleanly.
        assert!(!lot.move_objects());
        lot.set_move_objects(true);
        assert!(lot.move_objects());
        lot.set_move_objects(false);
        assert!(!lot.move_objects());

        // add_funds updates budget + globals 13/14 and clamps to the exact
        // lossless script-visible range [-327_689_999, 327_679_999].
        assert_eq!(lot.add_funds(500).unwrap(), 1500);
        assert_eq!(lot.world().budget.funds, 1500);
        assert_eq!(lot.world().globals[13], 1500);
        assert_eq!(lot.world().globals[14], 0);
        assert_eq!(lot.add_funds(-2000).unwrap(), -500);
        assert_eq!(lot.world().budget.funds, -500);
        assert_eq!(lot.add_funds(i32::MAX).unwrap(), 327_679_999);
        assert_eq!(
            i32::from(lot.world().globals[14]) * 10_000 + i32::from(lot.world().globals[13]),
            327_679_999
        );
        assert_eq!(lot.add_funds(i32::MIN).unwrap(), -327_689_999);
        assert_eq!(lot.world().globals[14], -32768);
        assert_eq!(lot.world().globals[13], -9999);
        assert_eq!(
            i32::from(lot.world().globals[14]) * 10_000 + i32::from(lot.world().globals[13]),
            -327_689_999
        );

        // Budget mode (global 32 == 1): World::set_funds is a no-op, preserving
        // both budget.funds and globals 13/14.
        lot.world.globals[32] = 1;
        lot.world.budget.funds = 250;
        let g13_before = lot.world().globals[13];
        let g14_before = lot.world().globals[14];
        assert_eq!(lot.add_funds(750).unwrap(), 250);
        assert_eq!(lot.world().budget.funds, 250);
        assert_eq!(lot.world().globals[13], g13_before);
        assert_eq!(lot.world().globals[14], g14_before);

        // set_hour rejects >= 24 and updates globals 0/4/5/6 + marks room lighting on period change.
        // Sims.exe 0x46d525 periods: 0..=5 => 2 (night), 6 => 3 (dawn),
        // 7..=17 => 0 (day), 18 => 1 (dusk), 19..=23 => 2 (night).
        assert!(matches!(lot.set_hour(24), Err(OrderError::Refused(_))));
        assert!(matches!(lot.set_hour(255), Err(OrderError::Refused(_))));
        lot.world.rooms.pending = 0;
        lot.set_hour(18).unwrap();
        assert_eq!(lot.world().globals[0], 18);
        assert_eq!(lot.world().globals[4], 1);
        assert_eq!(lot.world().globals[5], 0);
        assert_eq!(lot.world().globals[6], 0);
        assert_eq!(
            lot.world().rooms.pending,
            3,
            "period change must mark rooms for light recount"
        );
        lot.set_hour(22).unwrap();
        assert_eq!(lot.world().globals[4], 2);
        lot.set_hour(6).unwrap();
        assert_eq!(lot.world().globals[4], 3);
        lot.set_hour(12).unwrap();
        assert_eq!(lot.world().globals[4], 0);
        lot.set_hour(3).unwrap();
        assert_eq!(lot.world().globals[4], 2);

        // Halted lot refuses add_funds and set_hour.
        lot.halted = true;
        assert!(matches!(lot.add_funds(10), Err(OrderError::Halted)));
        assert!(matches!(lot.set_hour(10), Err(OrderError::Halted)));
    }

    /// The live panel's write of a person's sign (`0x51cd44`) goes into
    /// person data 70 only where it is 0, and only for a person.
    #[test]
    fn a_sign_is_saved_only_over_none() {
        use sims_formats::saved_objects::{Interaction, Person, Slot};
        use sims_sim::Object;
        let interaction = Interaction {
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
        let object = |id: u16, person: Option<Person>| Object {
            id,
            guid: 1,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data: vec![0; 72],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: vec![Slot {
                unknown: 0,
                object: 0,
            }],
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: person.map(Box::new),
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        };
        let person = |sign: i16| {
            let mut data = vec![0; 256];
            data[70] = sign;
            Person {
                animation_events: 0,
                engaged: 0,
                appearance: Default::default(),
                accessories: Vec::new(),
                animations: Default::default(),
                routing_state: 0,
                floats: [0.0; 9],
                previous_motives: [0.0; 16],
                motives: [0.0; 16],
                data,
                routing_frames: 0,
                active: interaction.clone(),
                last: interaction.clone(),
                queue: Vec::new(),
                object_uses: Vec::new(),
                motive_deltas: Vec::new(),
            }
        };
        let mut world = World::empty();
        world.objects.insert(1, object(1, Some(person(0))));
        world.objects.insert(2, object(2, Some(person(4))));
        world.objects.insert(3, object(3, None));
        let mut lot = lot(world, true, Frames::parse("none").unwrap());
        let sign = |lot: &Lot, id: u16| lot.world.objects[&id].person.as_ref().unwrap().data[70];
        assert!(lot.save_sign(1, 9));
        assert_eq!(sign(&lot, 1), 9);
        assert!(!lot.save_sign(1, 3), "a sign once saved stays");
        assert_eq!(sign(&lot, 1), 9);
        assert!(!lot.save_sign(2, 7));
        assert_eq!(sign(&lot, 2), 4);
        assert!(!lot.save_sign(3, 7), "not a person");
        assert!(!lot.save_sign(4, 7), "no such object");
        assert_eq!(lot.world.objects[&3].data[..], [0; 72][..]);
    }

    /// The Relationships card balloon's write (`0x528c9c` -> `0x4ea662`) updates
    /// data word 70 on the first live person of `guid` (`0x4e9608`), or else
    /// falls back to the first neighbor record (`0x4ea192`), and only writes
    /// when `data[70] == 0`.
    #[test]
    fn save_sign_for_guid_writes_on_lot_person_or_off_lot_neighbor_record_when_zero() {
        use sims_formats::saved_objects::{Interaction, Person, Slot};
        use sims_sim::Object;
        use sims_sim::neighbors::Neighbor;

        let interaction = Interaction {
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
        let make_person_obj = |id: u16, guid: u32, sign: i16| {
            let mut data = vec![0; 88];
            data[70] = sign;
            Object {
                id,
                guid,
                footprint: [0; 4],
                position: [0; 3],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: [0; 8].into(),
                data: vec![0; 72],
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: Vec::new(),
                relationship_flag: -1,
                relationships: Vec::new(),
                slots: vec![Slot {
                    unknown: 0,
                    object: 0,
                }],
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: Some(Box::new(Person {
                    animation_events: 0,
                    engaged: 0,
                    appearance: Default::default(),
                    accessories: Vec::new(),
                    animations: Default::default(),
                    routing_state: 0,
                    floats: [0.0; 9],
                    previous_motives: [0.0; 16],
                    motives: [0.0; 16],
                    data,
                    routing_frames: 0,
                    active: interaction.clone(),
                    last: interaction.clone(),
                    queue: Vec::new(),
                    object_uses: Vec::new(),
                    motive_deltas: Vec::new(),
                })),
                registry_word: None,
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            }
        };
        let make_neighbor = |id: i16, guid: u32, sign: i16| {
            let mut data = vec![0; 88];
            data[70] = sign;
            Neighbor {
                id,
                guid,
                revision: 1,
                data,
                relationships: Vec::new(),
                friends: 0,
                stale: false,
            }
        };

        let mut world = World::empty();
        // GUID 100: on-lot person (`data[70] == 0`) + neighbor record (`data[70] == 0`)
        world.objects.insert(1, make_person_obj(1, 100, 0));
        world.people.push(1);
        // GUID 101: on-lot person (`data[70] == 5`) + neighbor record (`data[70] == 0`)
        world.objects.insert(2, make_person_obj(2, 101, 5));
        world.people.push(2);
        // GUID 200: off-lot neighbor (`data[70] == 0`)
        // GUID 201: off-lot neighbor (`data[70] == 8`)
        // GUID 202: off-lot neighbor (`data[70] == -2`, negative stays untouched)
        world.neighbors.slots = vec![
            Some(make_neighbor(1, 100, 0)),
            Some(make_neighbor(2, 101, 0)),
            Some(make_neighbor(3, 200, 0)),
            Some(make_neighbor(4, 201, 8)),
            Some(make_neighbor(5, 202, -2)),
        ];
        let mut lot = lot(world, true, Frames::parse("none").unwrap());

        // On-lot GUID 100: writes on-lot person only, leaves neighbor record 0 (`0x4ea662`).
        assert!(lot.save_sign_for_guid(100, 3));
        assert_eq!(lot.world.objects[&1].person.as_ref().unwrap().data[70], 3);
        assert_eq!(lot.world.neighbors.first_of(100).unwrap().data[70], 0);
        assert!(!lot.save_sign_for_guid(100, 7));

        // On-lot GUID 101 with nonzero on-lot sign: does NOT fall back to neighbor record.
        assert!(!lot.save_sign_for_guid(101, 9));
        assert_eq!(lot.world.objects[&2].person.as_ref().unwrap().data[70], 5);
        assert_eq!(lot.world.neighbors.first_of(101).unwrap().data[70], 0);

        // Off-lot GUID 200: falls back to neighbor record (`0x4ea693` -> `0x4ea192`).
        assert!(lot.save_sign_for_guid(200, 11));
        assert_eq!(lot.world.neighbors.first_of(200).unwrap().data[70], 11);
        assert!(!lot.save_sign_for_guid(200, 4));
        assert_eq!(lot.world.neighbors.first_of(200).unwrap().data[70], 11);

        // Off-lot nonzero (positive or negative) stays untouched.
        assert!(!lot.save_sign_for_guid(201, 2));
        assert_eq!(lot.world.neighbors.first_of(201).unwrap().data[70], 8);
        assert!(!lot.save_sign_for_guid(202, 2));
        assert_eq!(lot.world.neighbors.first_of(202).unwrap().data[70], -2);
        assert!(!lot.save_sign_for_guid(999, 2));
    }

    #[test]
    fn refresh_visible_people_matches_house_view_visibility_and_zero_delta() {
        use sims_content::Clip;
        use sims_core::F32;
        use sims_formats::saved_objects::{Interaction, Person, Slot};
        use sims_sim::Object;
        use sims_sim::animator::{Animator, Base, Layer};

        let make_person = |id: u16, tile: [i32; 3], upper_flag: i16| {
            let mut data = vec![0; 88];
            data[40] = upper_flag;
            let interaction = Interaction {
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
            Object {
                id,
                guid: u32::from(id),
                footprint: [0; 4],
                position: [tile[0] * 16 + 8, tile[1] * 16 + 8, tile[2]],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: [0; 8].into(),
                data: vec![0; 72],
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: Vec::new(),
                relationship_flag: -1,
                relationships: Vec::new(),
                slots: vec![Slot {
                    unknown: 0,
                    object: 0,
                }],
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: Some(Box::new(Person {
                    animation_events: 0,
                    engaged: 0,
                    appearance: Default::default(),
                    accessories: Vec::new(),
                    animations: Default::default(),
                    routing_state: 0,
                    floats: [0.0; 9],
                    previous_motives: [0.0; 16],
                    motives: [0.0; 16],
                    data,
                    routing_frames: 0,
                    active: interaction.clone(),
                    last: interaction,
                    queue: Vec::new(),
                    object_uses: Vec::new(),
                    motive_deltas: Vec::new(),
                })),
                registry_word: None,
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            }
        };

        let mut world = World::empty();
        world.size = 64;
        // Tick 11 has finished (`ticks == 11`, animators left at tick 10 -> clock 500).
        world.ticks = 11;

        // 1: visible on level 1 inside (1..63, 1..63)
        // 2: off-lot border tile x=0 on level 1 (must be skipped)
        // 3: off-lot border tile y=63 on level 1 (must be skipped)
        // 4: upper floor z=2 with data[40]=0 (must be skipped at level 1)
        // 5: upper floor z=2 with data[40]=1 (must be refreshed at level 1)
        // 6: higher floor z=3 with data[40]=1 (must be skipped at level 1)
        let specs = [
            (1u16, [10, 10, 1], 0i16),
            (2u16, [0, 10, 1], 0i16),
            (3u16, [10, 63, 1], 0i16),
            (4u16, [10, 10, 2], 0i16),
            (5u16, [10, 10, 2], 1i16),
            (6u16, [10, 10, 3], 1i16),
        ];
        for (id, tile, upper) in specs {
            world.objects.insert(id, make_person(id, tile, upper));
            world.order.push(id);
            world.people.push(id);
            let mut fg = Layer::start("walk_loop", F32::from_f32(1000.0), 30, true, 0, false, 6);
            fg.mode = 1;
            fg.set_speed(F32::from_f32(1.4));
            fg.update(450).unwrap();
            fg.update(500).unwrap();
            assert!(!fg.interpolate());
            let mut anim = Animator::new(500);
            anim.base = Base::Empty;
            anim.skin_clock = 500;
            anim.foreground = Some(fg);
            world.animators.insert(id, anim);
        }

        let mut lot = lot(world, true, Frames::parse("none").unwrap());
        lot.program.animations.insert(
            "synthetic.bcf",
            Clip {
                name: "walk_loop".into(),
                skill: "walk_loop".into(),
                duration: 1000.0f32.to_bits(),
                distance: 0.0f32.to_bits(),
                moving: true,
                frames: 30,
                motions: 1,
                tracks: Vec::new(),
                channels: Vec::new(),
                samples: [0, 0],
            },
        );
        lot.program.animations.insert_samples("walk_loop");

        let before_phase_1 = lot.world.animators[&1].foreground.as_ref().unwrap().phase;
        let before_phase_2 = lot.world.animators[&2].foreground.as_ref().unwrap().phase;

        // First refresh at level 1 (`0x4b1bda` on Live Mode pause): advances +50 ms to clock 550.
        let first = lot.refresh_visible_people_at_level(1).unwrap();
        assert_eq!(first.refreshed, 2);
        assert!(first.sounds.is_empty());
        for refreshed_id in [1u16, 5] {
            let a = &lot.world.animators[&refreshed_id];
            let fg = a.foreground.as_ref().unwrap();
            assert_eq!(a.clock, 550, "person {refreshed_id} should refresh to 550");
            assert_eq!(fg.current, 550);
            assert_eq!(fg.previous, 500);
            assert!(fg.phase.to_f32() > before_phase_1.to_f32());
            assert!(!fg.interpolate());
        }
        for skipped_id in [2u16, 3, 4, 6] {
            let a = &lot.world.animators[&skipped_id];
            let fg = a.foreground.as_ref().unwrap();
            assert_eq!(a.clock, 500, "person {skipped_id} should stay at 500");
            assert_eq!(fg.current, 500);
            assert_eq!(fg.previous, 450);
            assert_eq!(fg.phase, before_phase_2);
        }

        // Second refresh at the same tick (e.g. rotating while paused, `0x4a7f9b`):
        // elapsed == 0 keeps phase unchanged and sets `previous == current` so
        // `Layer::interpolate()` becomes `true`.
        let phase_after_first = lot.world.animators[&1].foreground.as_ref().unwrap().phase;
        let second = lot.refresh_visible_people_at_level(1).unwrap();
        assert_eq!(second.refreshed, 2);
        assert!(second.sounds.is_empty());
        let fg1 = lot.world.animators[&1].foreground.as_ref().unwrap();
        assert_eq!(fg1.current, 550);
        assert_eq!(fg1.previous, 550);
        assert_eq!(fg1.phase, phase_after_first);
        assert!(fg1.interpolate());

        // `rotate_view_at_level` respects the active camera floor (`[house_view + 0x18]`):
        // rotating at level 1 leaves floor-2 person 4 (and floor-3 person 6) untouched at
        // clock 500, while rotating at level 2 refreshes both to clock 550 (leaving
        // off-lot border person 3 untouched).
        assert_eq!(lot.rotate_view_at_level(1, 1), Ok(true));
        assert_eq!(lot.view_rotation(), 1);
        assert_eq!(
            lot.world.animators[&4].clock, 500,
            "level-1 rotate_view_at_level must not refresh floor-2 person 4"
        );
        assert_eq!(lot.rotate_view_at_level(2, 2), Ok(true));
        assert_eq!(lot.view_rotation(), 2);
        assert_eq!(
            lot.world.animators[&4].clock, 550,
            "level-2 rotate_view_at_level must refresh floor-2 person 4"
        );
        assert_eq!(
            lot.world.animators[&6].clock, 550,
            "level-2 rotate_view_at_level must refresh z=3 data[40]=1 person 6"
        );
        assert_eq!(
            lot.world.animators[&3].clock, 500,
            "off-lot border person 3 must stay unrefreshed at level 2"
        );

        // `level == i8::MAX` must not overflow `level + 1`.
        let max_level = lot.refresh_visible_people_at_level(i8::MAX).unwrap();
        assert_eq!(max_level.refreshed, 4);
    }

    #[test]
    fn refresh_visible_people_and_rotate_view_refresh_visible_animators() {
        use sims_formats::saved_objects::{Interaction, Person, Slot};
        use sims_sim::Object;
        use sims_sim::animator::LOADED;

        let interaction = Interaction {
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
        let make_person = |id: u16, pos: [i32; 3]| Object {
            id,
            guid: 0x2222,
            footprint: [0; 4],
            position: pos,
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
                Slot {
                    unknown: 0,
                    object: 0,
                },
                Slot {
                    unknown: 0,
                    object: 0,
                },
            ],
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: Some(Box::new(Person {
                animation_events: 0,
                engaged: 0,
                appearance: Default::default(),
                accessories: Vec::new(),
                animations: Default::default(),
                routing_state: 0,
                floats: [0.0; 9],
                previous_motives: [0.0; 16],
                motives: [0.0; 16],
                data: vec![0; 256],
                routing_frames: 0,
                active: interaction.clone(),
                last: interaction.clone(),
                queue: Vec::new(),
                object_uses: Vec::new(),
                motive_deltas: Vec::new(),
            })),
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: id == 1,
        };
        let mut world = World::empty();
        world.size = 8;
        world.ticks = 100;
        world.objects.insert(1, make_person(1, [40, 40, 1])); // visible on level 1
        world.objects.insert(2, make_person(2, [-16, -16, 1])); // off-lot
        // Upper-floor (z == 2, level == 1) visibility tests word 40 (0x4b1c64,
        // offset 0x5dc), NOT word 30.
        let mut upper_word30 = make_person(3, [40, 40, 2]);
        upper_word30.person.as_mut().unwrap().data[30] = 1;
        let mut upper_word40 = make_person(4, [40, 40, 2]);
        upper_word40.person.as_mut().unwrap().data[40] = 1;
        world.objects.insert(3, upper_word30);
        world.objects.insert(4, upper_word40);
        world.people = vec![1, 2, 3, 4];
        for id in 1..=4 {
            world.animators.insert(id, LOADED);
        }
        let mut lot = lot(world, true, Frames::parse("none").unwrap());

        // refresh_visible_people refreshes visible person 1 and upper-floor
        // word-40 person 4, while skipping off-lot 2 and word-30-only person 3.
        assert_eq!(lot.refresh_visible_people(), Ok(()));
        assert_eq!(lot.world.animators[&1].clock, LOADED.clock_at(100));
        assert_eq!(lot.world.animators[&2].clock, 0);
        assert_eq!(lot.world.animators[&3].clock, 0);
        assert_eq!(lot.world.animators[&4].clock, LOADED.clock_at(100));

        // rotate_view with unchanged rotation is a no-op; changing rotation refreshes.
        lot.world.ticks = 300;
        assert_eq!(lot.rotate_view(0), Ok(false));
        assert_eq!(lot.world.animators[&1].clock, LOADED.clock_at(100));
        assert_eq!(lot.world.animators[&4].clock, LOADED.clock_at(100));
        assert_eq!(lot.rotate_view(1), Ok(true));
        assert_eq!(lot.view_rotation(), 1);
        assert_eq!(lot.world.animators[&1].clock, LOADED.clock_at(300));
        assert_eq!(lot.world.animators[&2].clock, 0);
        assert_eq!(lot.world.animators[&3].clock, 0);
        assert_eq!(lot.world.animators[&4].clock, LOADED.clock_at(300));
    }

    #[test]
    fn event_owner_icon_trigger_runs_show_situation_info_and_auto_save_is_transient() {
        use sims_content::{Catalog, Object as CatalogObject};
        use sims_formats::behavior::{Behavior, Instruction};
        use sims_formats::saved_objects::Frame;
        use sims_sim::Object;
        use std::sync::Arc;

        const OWNER_GUID: u32 = 0x00ab_cdef;
        const FILE: usize = 0;
        const MAIN_TREE: u16 = 4096;
        const SHOW_INFO_TREE: u16 = 4097;

        let make_behavior = |args: u8, instructions: Vec<Instruction>| Behavior {
            format: 0x8002,
            kind: 0,
            args,
            locals: 0,
            revision: 0,
            instructions,
        };
        let sleep_main = make_behavior(
            1,
            vec![Instruction {
                opcode: 0, // Sleep(param[0])
                on_true: 254,
                on_false: 255,
                operands: [0, 0, 0, 0, 0, 0, 0, 0],
            }],
        );
        // `show situation info`:
        //   0: My Attribute[0] := Literal 42  (opcode 2, Expression)
        //   1: Stack Object := My Object ID   (opcode 2, Expression)
        //   2: Notify Stack Object out of Idle (opcode 49)
        let show_info = make_behavior(
            0,
            vec![
                Instruction {
                    opcode: 2,
                    on_true: 1,
                    on_false: 255,
                    operands: [0, 0, 42, 0, 0, 5, 0, 7], // My Attr[0] = Literal 42
                },
                Instruction {
                    opcode: 2,
                    on_true: 2,
                    on_false: 255,
                    operands: [0, 0, 11, 0, 0, 5, 10, 3], // Stack Obj = My Data[11]
                },
                Instruction {
                    opcode: 49,
                    on_true: 254,
                    on_false: 255,
                    operands: [0; 8],
                },
            ],
        );

        let build_program = |trees: Vec<(u16, &str, Behavior)>| {
            let mut behaviors = BTreeMap::new();
            let mut names = BTreeMap::new();
            for (id, label, behavior) in trees {
                behaviors.insert(id, behavior);
                names.insert(id, label.to_owned());
            }
            let mut libraries = BTreeMap::new();
            libraries.insert(
                FILE,
                crate::Library::from(crate::LibraryData {
                    behaviors,
                    names,
                    ..crate::LibraryData::default()
                }),
            );
            Program {
                global: FILE,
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
            }
        };

        let catalog = Catalog {
            global: FILE,
            objects: vec![CatalogObject {
                guid: OWNER_GUID,
                resource: FILE,
                chunk: 4096,
                kind: 4,
                master: 0,
            }],
            by_guid: BTreeMap::from([(OWNER_GUID, 0)]),
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        let mut owner_obj = Object {
            id: 1,
            guid: OWNER_GUID,
            position: [40, 40, 1],
            footprint: [0; 4],
            unknown_short: 0,
            data: vec![0; 64],
            attributes: vec![0; 4],
            temps: vec![0; 8].into(),
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: vec![Frame {
                tree: MAIN_TREE,
                node: 0,
                stack_object: 0,
                primitive_state: 0,
                code_owner_type: 1,
                parameters: vec![50].into(),
                locals: Vec::new().into(),
            }],
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: Some(0),
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        };
        owner_obj.data[11] = 1; // My Object ID = 1
        owner_obj.set_countdown(50);

        let mut world = World::empty();
        world.size = 8;
        world.types.insert(1, OWNER_GUID);
        world.objects.insert(1, owner_obj);
        world.event_owner = 0;

        let mut lot_inst = lot(world, true, Frames::parse("none").unwrap());
        lot_inst.program = build_program(vec![
            (MAIN_TREE, "main", sleep_main.clone()),
            (SHOW_INFO_TREE, "Show Situation Info", show_info),
        ]);
        lot_inst.catalog = Arc::new(catalog);
        lot_inst.fast = crate::program::ProgramFast::build(&lot_inst.program, &lot_inst.catalog);

        // 1. No event owner -> silent no-op.
        let before_hash = lot_inst.world.hash();
        let no_owner = lot_inst.trigger_event_owner_icon().expect("no owner ok");
        assert!(!no_owner.ran);
        assert_eq!(lot_inst.world.hash(), before_hash);

        // 2. Event owner set -> runs "Show Situation Info" synchronously, sets
        //    attribute[0] = 42, wakes sleeping Main frame (param[0] & countdown = 0),
        //    and leaves the Main frame intact underneath.
        lot_inst.world.event_owner = 1;
        let triggered = lot_inst.trigger_event_owner_icon().expect("runs ok");
        assert!(triggered.ran);
        assert_eq!(lot_inst.world.objects[&1].attributes[0], 42);
        assert_eq!(lot_inst.world.objects[&1].stack.len(), 1);
        assert_eq!(lot_inst.world.objects[&1].stack[0].parameters[0], 0);
        assert_eq!(lot_inst.world.objects[&1].countdown(), Some(0));

        // 3. Yielding tree fails with native error 0x44f without mutating world
        //    or halting the lot.
        let yielding = make_behavior(
            1,
            vec![
                Instruction {
                    opcode: 2, // Param[0] := Literal 5
                    on_true: 1,
                    on_false: 255,
                    operands: [0, 0, 5, 0, 0, 5, 9, 7],
                },
                Instruction {
                    opcode: 0, // Sleep(Param[0])
                    on_true: 254,
                    on_false: 255,
                    operands: [0; 8],
                },
            ],
        );
        lot_inst
            .world
            .objects
            .get_mut(&1)
            .unwrap()
            .set_countdown(-1);
        lot_inst.program = build_program(vec![
            (MAIN_TREE, "main", sleep_main),
            (SHOW_INFO_TREE, "show situation info", yielding),
        ]);
        lot_inst.fast = crate::program::ProgramFast::build(&lot_inst.program, &lot_inst.catalog);
        let hash_before_fault = lot_inst.world.hash();
        let err = lot_inst
            .trigger_event_owner_icon()
            .expect_err("yielding sync tree must return 0x44f");
        match err {
            OrderError::Refused(fault) => match &*fault.trap {
                crate::TrapKind::Native { code, .. } => assert_eq!(*code, 0x44f),
                other => panic!("expected native 0x44f trap, got {other:?}"),
            },
            other => panic!("expected Refused, got {other:?}"),
        }
        assert_eq!(lot_inst.world.hash(), hash_before_fault);
        assert!(!lot_inst.halted);

        // 4. Owner without "show situation info" -> silent no-op.
        lot_inst.program = build_program(vec![]);
        lot_inst.fast = crate::program::ProgramFast::build(&lot_inst.program, &lot_inst.catalog);
        let missing = lot_inst
            .trigger_event_owner_icon()
            .expect("missing tree ok");
        assert!(!missing.ran);

        // 5. Simulator auto-save request flag (`cSimulator + 0xe0`): transient,
        //    does not alter World::hash(), cleared on take and on restore.
        let hash_before_autosave = lot_inst.world.hash();
        assert!(!lot_inst.auto_save_requested());
        lot_inst.request_auto_save();
        assert!(lot_inst.auto_save_requested());
        assert_eq!(lot_inst.world.hash(), hash_before_autosave);
        assert!(lot_inst.take_auto_save_requested());
        assert!(!lot_inst.auto_save_requested());
        assert!(!lot_inst.take_auto_save_requested());

        lot_inst.request_auto_save();
        let saved = lot_inst.save().expect("save");
        lot_inst.restore(saved).expect("restore");
        assert!(
            !lot_inst.auto_save_requested(),
            "restore must clear transient cSimulator+0xe0 auto-save flag (0x46cf41)"
        );
    }
}
