//! The options and outcome, and the smaller types the game holds: destination lots, choice openings, try-on targets, special panels, dirty rects, steady frames, pre-pause audio and the travel splash.

use super::*;

/// What the game is started with.
#[derive(Debug, Clone)]
pub struct Options {
    /// The install's root directory.
    pub install: PathBuf,
    /// A house file inside a neighborhood's `Houses` directory.
    pub house: PathBuf,
    /// Answers to the dialogs that offer a choice, in order, as with
    /// `sims boot --answers` (the Goths' house takes `3`, No to the Help
    /// System). A dialog shown once they run out waits for the player
    /// (`Lot::wait_for_answers`).
    pub answers: Vec<u8>,
    /// Step in play mode ([`Lot::step_play`]), which resets an object
    /// after its error and goes on, instead of strict mode ([`Lot::step`]),
    /// which stops the lot at the first error.
    pub play: bool,
    /// After which ticks the house view's frame is drawn, as far as it
    /// writes the simulation's state (`sims_vm::frame`). When the
    /// original draws one is up to its main loop, not the simulation; the
    /// default is the schedule of the captures of the Goth house without
    /// input. A replay of a recording takes the recording's.
    pub frames: Frames,
}

/// What the host should do after an input.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The picture changed.
    pub redraw: bool,
    /// The player asked for a photo of the view.
    pub photo: bool,
    /// The player accepted a Save action from the Options panel (`0x51687e -> 0x4f26cf`).
    pub save: bool,
    /// The player accepted Quit from the Options panel (`0x516866..0x51686c`).
    pub quit: bool,
    /// The player accepted returning to the Neighborhood screen (`0x5170f0..0x51713c`).
    pub neighborhood: bool,
    /// The player clicked the Options → Saves ("Load / Manage Saves") button.
    pub open_save_manager: bool,
    /// The player clicked the Options → Co-op button.
    pub open_coop_lobby: bool,
    /// The player clicked the Camera-panel Photo Album button (`CamViewAlbum`).
    pub open_photo_album: bool,
}

impl Outcome {
    pub(super) fn redraw() -> Self {
        Self {
            redraw: true,
            ..Self::default()
        }
    }
}

/// Real neighborhood / destination lot metadata supplied to destination lot
/// pickers (`Dialog` kinds `5, 7, 8, 11, 13`) so picker rows show real installed
/// lot names, street addresses, and descriptions with zero hardcoded game prose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecialLotEntry {
    pub lot_id: u16,
    pub name: String,
    pub address: Option<String>,
    pub description: String,
    pub zoning: i16,
}

/// What a choice dialog's view opens on.
pub(super) enum ChoiceOpening {
    /// The person as they are, with the first item equal to their current
    /// row chosen (`0x56d3d9`, then `0x56d852` on OK), or none.
    Current(Option<ShopPreviewTarget>),
    /// The first item: the Charm's preset 0.
    First,
}

/// Outfit / skin / pet target resolved for live 3D "Try On" turntable preview rendering.
#[derive(Debug, Clone)]
pub(super) struct ShopPreviewTarget {
    pub(super) person: u16,
    pub(super) suit: String,
    pub(super) row: Option<String>,
    /// For a pet adoption preview, the pet's skeleton (its type's body
    /// string 0, `STR# 200[0]`); `None` renders a human with a head.
    pub(super) pet_skeleton: Option<String>,
}

impl ShopPreviewTarget {
    pub(super) fn human(person: u16, suit: String, row: Option<String>) -> Self {
        Self {
            person,
            suit,
            row,
            pet_skeleton: None,
        }
    }
}

/// Active VM special panel (`Dialog` kinds `5..=15`) currently presented in UI.
#[derive(Debug, Clone)]
pub(super) struct ActiveSpecialPanel {
    pub(super) tick: u32,
    pub(super) request: SpecialPanelRequest,
    pub(super) coop_dialog_id: Option<NetDialogId>,
    pub(super) responses: BTreeMap<String, SpecialPanelResponse>,
    pub(super) preview_targets: BTreeMap<String, ShopPreviewTarget>,
    /// Where the panel came from: `true` for [`Game::preview_special_panel`]
    /// (nothing answers the VM, and [`Game::sync_special_panel`] keeps it
    /// open), `false` for a VM request. Set on every open or replacement.
    pub(super) preview: bool,
}

impl ActiveSpecialPanel {
    /// Whether this panel already presents the VM's `shown` request. A
    /// preview never does, even one with the same request at tick 0: the
    /// real request must replace it, or a pick would close the preview and
    /// leave the VM waiting.
    pub(super) fn shows(
        &self,
        shown: &ShownSpecialPanel,
        coop_dialog_id: Option<NetDialogId>,
    ) -> bool {
        !self.preview
            && self.tick == shown.tick
            && self.request == shown.request
            && self.coop_dialog_id == coop_dialog_id
    }
}

/// Dirty rects written on top of `self.canvas` after `LotCache` during the last
/// clean Live-mode frame.
#[derive(Debug, Default)]
pub(super) struct LotRestoreDirty {
    /// Regions whose color, depth, and pick-id planes may have been modified.
    pub(super) full: Vec<[i32; 4]>,
    /// Regions where only `canvas.color` was modified (2D Live HUD & queue).
    pub(super) color_only: Vec<[i32; 4]>,
}

/// Conservative invariant key for steady-state Tier-2 lot frames where all
/// non-people pixels (lot surface, HUD, overlays) are guaranteed unchanged and
/// pixel differences are strictly bounded by `prev_dynamic_rects ∪ cur_dynamic_rects`.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SteadyFrameKey {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) viewport: (u32, u32),
    pub(super) camera: Camera,
    pub(super) ticks: u32,
    pub(super) restore_generation: u64,
    pub(super) world_sound_rev: u64,
    pub(super) controls: sims_ui::hud::Controls,
    pub(super) selected: Option<u16>,
    pub(super) funds: i32,
    pub(super) paused: bool,
    pub(super) speed: i16,
    pub(super) return_speed: i16,
    pub(super) clock_nonzero: bool,
    pub(super) queue: sims_ui::queue::Queue,
    pub(super) hud_items: Vec<sims_ui::hud::Item>,
    pub(super) event_icon: Option<sims_ui::frame::Rect>,
}

pub(super) enum OutfitSaveLocation {
    Home(String),
    Visit(sims_vm::travel::TravelSession),
}

/// One pre-boundary audio event queued on [`Game`] ahead of the final deferred
/// `SoundEvent::Pause` / `Unpause` dispatch.
#[derive(Debug, Clone)]
pub(crate) enum PrePauseAudio {
    Sound(SoundEvent),
    Pause(bool),
}

/// Maximum simulation ticks a destination lot may keep `cWinPictureSplashDialog`
/// (`0x66d074`) visible without running Generic Sims Call 3 (`0x44fb41`) before
/// safe fallback dismissal reveals the lot.
pub(crate) const TRAVEL_SPLASH_FALLBACK_TICKS: u32 = 90;

/// Maximum presentation-clock duration (microseconds) a travel splash may stay
/// visible without Generic Sims Call 3 firing (prevents paused or scriptless
/// lots from ever stalling behind the splash).
pub(crate) const TRAVEL_SPLASH_FALLBACK_US: u64 = 4_000_000;

/// Active `cWinPictureSplashDialog` (`0x66d074`, `0x4fc416` → `0x4fc3ca`)
/// presentation state shown while an arriving destination lot places the
/// traveling family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TravelSplashState {
    pub(super) kind: sims_ui::loading::TravelSplashKind,
    pub(super) opened_sim_ticks: u32,
    pub(super) opened_clock_us: u64,
}
