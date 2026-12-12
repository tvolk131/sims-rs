//! The lot and what it reports: frames, load reports, rollbacks, asking dialogs and panels, menus and errors.

use super::*;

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
    /// The surface catalogs, with each listed floor pattern's category from
    /// the same scan ([`Surfaces::build_with_floor_categories_and_pool`]).
    pub surfaces: sims_content::Result<(Surfaces, sims_content::FloorCategories)>,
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
    /// serialized in [`Saved`](save::Saved).
    pub(crate) nonzero_low_pointer_checks: BTreeSet<(u16, u16, u16)>,
    /// Newly joined household members whose eager home-lot placement was
    /// deferred to a resuming departure tail expected to run Generic Sims Call
    /// routine 32. Placed and cleaned up automatically if the tail exits early
    /// without creating them; serialized in [`Saved`](save::Saved) (format 17+).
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

pub(super) fn alloc_buy_cursor_token() -> u64 {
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
    pub(crate) token: u64,
    pub(crate) cursor_lead: u16,
    pub(crate) held_lead: u16,
    pub(crate) existing: bool,
    pub(crate) owned_ids: BTreeSet<u16>,
    pub(crate) cursor: BuyCursor,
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
    pub(super) registry_words: Vec<(u16, Option<i32>)>,
}

impl Rollback {
    /// Takes the objects out of `snapshot`, a clone of the lot's world taken
    /// before the tick.
    pub(super) fn take(snapshot: &mut World) -> Self {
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
    pub(super) fn restore(self, snapshot: &mut World) {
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
pub(super) enum Stop {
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
    pub(super) fn into_step(self) -> StepError {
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
pub(super) struct LotPlayer<'a> {
    pub(super) answers: &'a mut Answers,
    pub(super) special_panels: &'a mut VecDeque<SpecialPanelResponse>,
    pub(super) wait_for_books: bool,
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

/// What [`Lot::place_floor_marker`] did: the marker put down for the
/// selected person (`0x48cbec`), or None when none stands, and the requests
/// to the sound system the marker's Init, first turn and any removal made.
/// A marker made and removed at once is also in [`Lot::take_removed`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloorClick {
    pub marker: Option<u16>,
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
