//! The game without its window: a booted lot, stepped as the player's
//! speed asks, drawn with its people and the live-mode panel, and the
//! player's presses turned into what they ask for.
//!
//! The simulation runs in strict mode ([`Lot::step`]) unless
//! [`Options::play`] asks for play mode. In strict mode the first step
//! that fails stops the lot, which stays on screen as the failure left
//! it, with the failure written across the top. In play mode
//! ([`Lot::step_play`]) an object whose tick fails, usually on something
//! the simulation does not do yet, is reset as the original resets an
//! object after a SimAntics error, and the lot goes on; each new error
//! caught is logged and shown across the top for a while, and only a
//! failure play mode does not catch stops the lot.

use crate::coop::{
    CoopController, CoopPollOutput, CoopPumpStats, CoopStartOptions, CoopTransport, clipboard_copy,
    clipboard_paste, default_player_name, player_badge_color,
};
use crate::destination_picker::{
    DestinationMapPicker, DestinationPickerAction, DestinationPickerAssets, LotRefusal,
};
use crate::hud::{DialogKey, Hud, HudShared, HudStatic, OptionsDialog};
use crate::menu::{self, Listing, Menu};
use crate::pace::{self, Pace};
use crate::people::People;
use crate::pick;
use crate::sound;
use crate::view::{Move, View};
use sims_content::assets::Assets as ContentAssets;
use sims_content::ui_graphics::{US_ENGLISH, UiGraphics};
use sims_content::{
    Animations, ArchivePool, AvatarRegistry, Catalog, House, Index, Install, Neighborhood,
    People as ContentPeople, SurfacePlugin, Surfaces, Wardrobe,
};
use sims_net::{
    BuyBuildEdit, CameraRotation, Command as NetCommand, DialogId as NetDialogId, IrohConfig,
    ManifestDigest, PeerAddress, PlayerId as NetPlayerId, PlayerMode as NetPlayerMode,
    SimSpeed as NetSimSpeed,
};
use sims_people::{Cast, Library as PeopleLibrary, PreloadedCast};
use sims_render::build_preview::{
    self as render_build, RoofCatalog, RoofPitch as RenderRoofPitch, RoofPreviewConfig, RoofStyle,
    TerrainOverlay, TerrainTarget, TerrainTool as RenderTerrainTool, WaterAction, WaterOverlay,
    WaterTool as RenderWaterTool,
};
use sims_render::{BaseAssets, Camera, Canvas, Selected, Walls};
use sims_ui::art::Art;
use sims_ui::balloon::BalloonFadeState;
use sims_ui::book::{
    BookBadge, BookCommand, BookEntry, BookPage, BookStrings, ReferenceBookDialog,
    ReferenceBookSnapshot,
};
use sims_ui::build::{BuildSubtoolAction, RoofPitchPreset, TerrainSubtool, WaterSubtool};
use sims_ui::camera::{
    CameraButton, CameraCommand, CameraLayout, CameraPanel, CameraState, CameraStrings,
};
use sims_ui::command::{
    BuildItemId, BuildTool, Camera as UiCamera, Command, Mode, OptionsAction, OptionsToggle, Speed,
    VolumeChannel, Walls as UiWalls,
};
use sims_ui::coop::{
    ConnectionState as CoopConnectionState, CoopCommand, CoopHudOverlay, CoopLobbyDialog,
    CoopSnapshot, LobbyTab,
};
use sims_ui::dialog::DialogFadeState;
use sims_ui::options::{LotVisibility, OptionsState};
use sims_ui::phonebook::{
    PhoneBookCommand, PhoneBookDialog, PhoneBookEntry, PhoneBookSnapshot, PhoneBookStrings,
};
use sims_ui::queue::QueueSlideState;
use sims_ui::shop::{
    ChoiceDialog, CurrencyKind, ShopCommand, ShopItem, ShopKind, ShopPickerDialog, ShopSnapshot,
    ShopStrings, Wallet, WardrobeCategory,
};
use sims_vm::Program;
use sims_vm::ShownSpecialPanel;
use sims_vm::boot::save::Saved;
use sims_vm::boot::{
    AskingSpecialPanel, Frames, Lot, PreloadedBoot, StepError, default_character_name,
    load_ordered_wardrobe,
};
use sims_vm::play::{Recovery, ScriptError};
use sims_vm::{
    BuyCursor, FloorDragMode, FloorPlan, PanelMode, PoolMode, PoolPlan, RoofPitch as VmRoofPitch,
    RoofState, SkippedFrame, SoundEvent, SpecialPanelRequest, SpecialPanelResponse, TerrainMode,
    TerrainPlan, UiEffectEvent, WALL_ASCENDING, WALL_DESCENDING, WALL_EAST, WALL_NORTH, WALL_SOUTH,
    WALL_WEST, WallCursor, WallDragMode, WallFace, WallPlan, WallStyle, WallpaperDragMode,
    WallpaperPlan, WaterMode, WaterPlan,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod build_helpers;
mod camera;
mod coop_ui;
mod install;
mod labels;
mod panels;
mod step_report;
mod types;

use build_helpers::{
    BuildDrag, parse_base_roof_from_house_bytes, render_roof_pitch, terrain_coord_for_mode,
    terrain_overlay_for_drag, ui_roof_pitch_preset, vm_roof_pitch,
};
pub(crate) use camera::scroll_limits;
use camera::{
    centre_position, lot_point, native_zoom_or_rotate, person_rise, tile_vertex_point,
    viewport_for_controls,
};
use coop_ui::{
    CoopBuyPreview, CoopOverlayAction, CoopOverlayButtons, draw_coop_plumbob_diamond, keep,
};
use install::live_household;
pub use install::{InstallAssets, goth_house};
use labels::{
    body_shape, catalog_strings, category_outfits, charm_costume_label, charm_suit,
    definition_catalog_name, outfit_display_label, outfit_key, pet_breed_label, phonebook_eligible,
    same_trip, wardrobe_mode_category, wardrobe_mode_row,
};
pub use panels::MarkerTarget;
use panels::{
    TutorialMarker, build_default_shop_items, marker_target_rect, panel_mode_for,
    special_panel_cancel_response, ui_mode,
};
pub use pointer::PieKey;
#[cfg(test)]
use step_report::describe;
use step_report::{Errors, in_order, sync_speed_after_step};
use types::{
    ActiveSpecialPanel, ChoiceOpening, LotRestoreDirty, OutfitSaveLocation, ShopPreviewTarget,
    SteadyFrameKey, TravelSplashState,
};
pub use types::{Options, Outcome, SpecialLotEntry};
pub(crate) use types::{PrePauseAudio, TRAVEL_SPLASH_FALLBACK_TICKS, TRAVEL_SPLASH_FALLBACK_US};

/// The room word of an object in no room.
const NO_ROOM: i16 = -5;

/// How many ticks an error caught stays across the top: 10 seconds at
/// normal speed.
const SHOWN_TICKS: u32 = 200;

/// The most errors kept in the log; later ones are only counted.
const LOGGED: usize = 256;

/// The most different errors remembered, to show each once. Errors
/// after that are only counted.
const SEEN: usize = 4096;

/// The most sound requests kept for the host to take; the oldest go
/// first. A host that plays sound takes them every wake.
const SOUNDS_KEPT: usize = 4096;

/// How often the window draws the plumb bob's spin when nothing else
/// changes: 20 frames a second, this crate's choice (the original's frame
/// rate is not ported).
pub const SPIN_FRAME_US: u64 = 50_000;

/// Duration of the camera glide to a Sim when their portrait is clicked
/// again (`0x4c9a27`): the original's `[0x6c7788]`, 250 ms, which nothing
/// writes.
pub const CAMERA_PAN_DURATION_US: u64 = 250_000;

/// A camera glide from `start_origin` to `target_origin`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CameraPan {
    start_origin: [i32; 2],
    target_origin: [i32; 2],
    start_us: u64,
    duration_us: u64,
}

impl CameraPan {
    /// The origin at `now_us`, and whether the glide is over.
    ///
    /// The original's glide is linear in its millisecond clock. Each axis
    /// keeps a single-precision slope, `(target - start) / duration`
    /// (`0x4733b7`), and its value is `target - slope * (end - now)`
    /// (`0x473390`), rounded half away from zero (`0x4c9b4e`, `0x4c9b87`).
    /// The x axis glides in the original's column, ours plus
    /// [`crate::pick::ORIGIN_COLUMN`], which only moves where the rounding
    /// changes sign.
    fn sample(&self, now_us: u64) -> ([i32; 2], bool) {
        let duration = self.duration_us / 1000;
        let start = self.start_us / 1000;
        let (end, now) = (start + duration, now_us / 1000);
        if duration == 0 || now >= end {
            return (self.target_origin, true);
        }
        let remaining = (end - now) as f32;
        // In 64 bits, so no origin overflows; the result lies between the
        // two ends.
        let axis = |from: i64, to: i64| -> i64 {
            let slope = (to - from) as f32 / duration as f32;
            let value = to as f64 - f64::from(slope) * f64::from(remaining);
            let rounded = if value >= 0.0 {
                value + 0.5
            } else {
                value - 0.5
            };
            (rounded as i64).clamp(from.min(to), from.max(to))
        };
        let column = i64::from(crate::pick::ORIGIN_COLUMN);
        let [sx, sy] = self.start_origin.map(i64::from);
        let [tx, ty] = self.target_origin.map(i64::from);
        let clamp = |v: i64| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        (
            [
                clamp(axis(sx + column, tx + column) - column),
                clamp(axis(sy, ty)),
            ],
            false,
        )
    }
}

#[cfg(test)]
mod camera_pan_tests {
    use super::*;

    fn pan(from: [i32; 2], to: [i32; 2]) -> CameraPan {
        CameraPan {
            start_origin: from,
            target_origin: to,
            start_us: 1_000_000,
            duration_us: CAMERA_PAN_DURATION_US,
        }
    }

    #[test]
    fn the_glide_is_linear_over_250_milliseconds() {
        let p = pan([-1, 0], [99, -125]);
        assert_eq!(p.sample(1_000_000), ([-1, 0], false));
        // Halfway: x glides 0 -> 100 in the original's column; y's -62.5
        // rounds away from zero.
        assert_eq!(p.sample(1_125_000), ([49, -63], false));
        // 187 ms to go: 25.2 and -31.5.
        assert_eq!(p.sample(1_063_000), ([24, -32], false));
        // The clock is in whole milliseconds.
        assert_eq!(p.sample(1_062_999), p.sample(1_062_000));
        assert!(!p.sample(1_249_999).1);
        assert_eq!(p.sample(1_250_000), ([99, -125], true));
        assert_eq!(p.sample(9_000_000), ([99, -125], true));
    }

    #[test]
    fn extreme_origins_stay_between_the_ends() {
        let p = pan([i32::MAX, i32::MAX], [i32::MIN, i32::MIN]);
        assert_eq!(p.sample(1_000_000).0, [i32::MAX, i32::MAX]);
        let (mid, _) = p.sample(1_125_000);
        assert!(mid[0].abs() < 1 << 10 && mid[1].abs() < 1 << 10, "{mid:?}");
        assert_eq!(p.sample(1_250_000), ([i32::MIN, i32::MIN], true));
    }

    #[test]
    fn the_glide_moves_by_equal_steps() {
        let p = pan([0, 0], [500, 0]);
        let xs: Vec<i32> = (0..250)
            .map(|ms| p.sample(1_000_000 + ms * 1000).0[0])
            .collect();
        for w in xs.windows(2) {
            assert_eq!(w[1] - w[0], 2);
        }
    }
}

pub struct Game {
    lot: Lot,
    outfit_store: Option<(
        Arc<sims_sim::neighborhood_store::NeighborhoodStore>,
        OutfitSaveLocation,
    )>,
    // Home outfit writes advance the save fence even when the lot has not been saved:
    // the revision the last one left.
    home_outfit_revision: Option<u64>,
    lot_shape: sims_render::Lot,
    assets: sims_render::Assets,
    pub view: View,
    people: People,
    hud: Hud,
    pub pace: Pace,
    play: bool,
    /// Why the lot stopped, once it has.
    stopped: Option<String>,
    errors: Errors,
    /// Ordered sounds and committed co-op pause/unpause transitions emitted
    /// ahead of the deferred `SoundEvent::Pause` / `Unpause` boundary
    /// (`0x4ce5b0..0x4ce5d9`), including `0x4cee7f -> 0x4b1bda` pause-refresh
    /// callbacks and multi-batch co-op catch-up `Unpause -> sounds -> Pause`
    /// sequences.
    pre_pause_audio: VecDeque<PrePauseAudio>,
    /// Whether a Live pause toggle (`0x4cee52`), speed unpause, or Live-mode
    /// transition (`0x4ce4c4..0x4ce4d1`) recorded a deferred audio pause
    /// boundary paired with `pre_pause_audio`. `Feed::update` / `set_focused`
    /// reconciles this boundary against the latest committed effective pause
    /// state so it is still emitted even when that state matches the previously
    /// observed bit, without ever dispatching a stale pre-commit pause value.
    pending_audio_pause: bool,
    /// The steps' sound requests after the last pause boundary, in order,
    /// until the host takes them.
    sounds: VecDeque<SoundEvent>,
    /// UI Effect highlight requests from steps not yet taken by the host.
    ui_effects: VecDeque<UiEffectEvent>,
    /// Active UI Effect highlights (opcode 34, `0x476485`/`0x47690d`/`0x4769c3`).
    highlighted_buttons: BTreeSet<i16>,
    highlighted_portraits: BTreeSet<u32>,
    highlighted_relationships: BTreeSet<u32>,
    /// The tutorial highlight marker, while one is shown ([`sims_ui::tutorial`]).
    tutorial_marker: Option<TutorialMarker>,
    /// The marker cell last drawn, so a cell change asks for a frame.
    marker_cell_drawn: Option<u32>,
    /// A shell window (Save Manager, Photo Album, travel dialog) is drawn
    /// over this game, which hides the marker as a modal dialog does.
    shell_modal: bool,
    /// Saved offline pause state recorded when an unfocused co-op startup
    /// fails/cancels or a co-op session ends back to offline Live mode, so
    /// [`crate::sound::Feed`] can adopt the blur pause and restore this prior
    /// pause state when focus returns.
    offline_blur_saved_paused: Option<bool>,
    /// The dialog clipboard kept inside this game, or `None` to use the
    /// system's ([`Game::use_local_clipboard`]).
    local_clipboard: Option<String>,
    /// A short message about the last press, until the next one.
    note: Option<String>,
    /// Where the pointer is on the canvas, while it is over the window.
    pointer: Option<[i32; 2]>,
    /// Whether a right-click camera drag is active in the host window.
    /// While true, pointer hover/picking is suppressed so panning never
    /// highlights or lists objects sliding under the drag-start pixel.
    camera_dragging: bool,
    /// Where the last Camera Mode lot click was (`0x4ab80d` records the
    /// pointer at `+0x4c4`/`+0x4c8`), for [`Game::take_photo`]'s frame.
    photo_point: Option<[i32; 2]>,
    /// What the last synthetic special-panel preview would have sent the VM
    /// ([`Game::preview_special_panel`]), for tests.
    preview_reply: Option<SpecialPanelResponse>,
    /// The object the pointer last reached on the lot, if it is still on
    /// it.
    reached: Option<u16>,
    /// The marker a live-mode press on the floor put down
    /// ([`sims_vm::boot::Lot::place_floor_marker`]) while its pie menu is
    /// open: a pick from the menu leaves it to its entry, and a menu that
    /// closes with no pick removes it (`0x48d310`).
    floor_marker: Option<u16>,
    /// The pie menu listed when the pointer reached an object: for whom,
    /// on what, and the listing, until a click opens it.
    listed: Option<(u16, u16, Result<Listing, String>)>,
    /// The entry of the open pie menu the pointer last highlighted
    /// ([`Game::highlight`]).
    highlighted: Option<usize>,
    /// The press Space on an open pie dispatches again once the next Sim's
    /// selection is applied (co-op, where selecting is a lockstep command).
    pie_repress: Option<pointer::PieRepress>,
    /// The Sim Space centres on once its selection is applied (co-op,
    /// where selecting is a lockstep command).
    space_centre: Option<u16>,
    /// The Buy Mode catalog item currently armed for placement (`0x486f5a`).
    buy_selected: Option<u32>,
    /// The active Buy Mode `"Tile Cursor"` and held catalog object, once the
    /// pointer has entered the house view (`0x487d3d`).
    buy_cursor: Option<BuyCursor>,
    /// Whether the pointer is currently inside the house view in Buy Mode
    /// (`[tool + 0x97]`, `0x487d3d` / `0x487d4e`), so re-entering after
    /// leaving onto the catalog recreates the preview via `0x486f5a`.
    buy_in_house: bool,
    /// Last Buy Mode catalog GUID instantiated by `0x486f5a` (`tool[0x12]`).
    buy_last_guid: Option<u32>,
    /// Tool-stored Buy Mode facing (`tool[0x10]`, initialized by `0x486f5a`
    /// when switching catalog GUIDs and updated on placement commit
    /// `0x486ada`).
    buy_facing: Option<i16>,
    /// The screen anchor of an active Buy Mode left-button press over the lot
    /// (`0x485f98`), for drag-to-rotate (`dx^2 + dy^2 > 36`, `0x485a2e`) and
    /// commit on release (`0x4864d0`).
    buy_dragging: Option<[i32; 2]>,
    /// The release's drag anchor (`+0x64`, `+0x68`): the point of the last
    /// ordinary Buy Mode press over the lot (`0x486233`), kept after its
    /// release. The release places after a drag of 2 pixels or more from
    /// it (`0x486700..0x48671e`). The move's rotation and the grab offset
    /// measure from the press point (`+0x5c`, `+0x60`), `buy_dragging`.
    buy_anchor: Option<[i32; 2]>,
    /// The point of a door/window drag press (`press_wall_sale`), which
    /// writes the press point but not `buy_anchor`. Its release, when it
    /// is the ordinary one (Control let go), measures from `buy_anchor`.
    wall_sale_press: Option<[i32; 2]>,
    /// Screen-pixel offset from the picked-up object's projected origin to the
    /// pickup click point (`[tool + 0x50]`, `[tool + 0x54]`, `0x486960`),
    /// subtracted before terrain unprojection in `0x485a2e`. Zero for new
    /// catalog purchases (`0x486f5a`).
    buy_grab_offset: [i32; 2],
    /// Native `[tool + 0x81]`: whether releasing the left mouse button commits
    /// the held Buy Mode object (`true` when pressing with an already-active
    /// cursor; `false` on initial Hand Tool pickup until dragged ≥ 2 px,
    /// `0x485f98` / `0x4864d0`).
    buy_commit_on_release: bool,
    /// Saved Live-mode control panel expanded state (`0x4cea5d`), restored
    /// when returning from Buy/Build/Options back to Live Mode.
    live_panel_expanded: bool,
    /// Each build and buy tool's last play of its 400 ms limited sounds
    /// (`0x492a72`..`0x492b36`), kept from the lot's opening.
    tool_sounds: tool_sounds::ToolSounds,
    /// Whether the Buy catalog's popup card is up: laid out since the
    /// mode was last entered, and shown by the last frame if one was
    /// drawn since. A press that swaps the selected item, dropping and
    /// laying out the card again, plays no second `UI_whoosh`, however
    /// many presses come between frames ([`Game::layout_buy`]). A mode
    /// change or a load puts it down.
    buy_popup_up: bool,
    /// The co-op modes presses asked for from a collapsed panel, still in
    /// flight: the first the session takes expands the panel with a
    /// whoosh (`0x4cfc75(0, 0)`), and the session taking any mode clears
    /// them ([`Game::set_mode_expanding`]).
    coop_expand_whoosh: Vec<Mode>,
    /// Whether Shift is currently held (`VK_SHIFT`, `0x4864f9`), which rearms
    /// any Buy Mode item for repeat purchase on placement (`0x48680f`), and
    /// switches Build Mode Wall/Floor/Wallpaper tools to Room-Box / Room-Fill.
    shift_held: bool,
    /// Whether Ctrl is currently held (`VK_CONTROL`), which switches Build Mode
    /// Wall/Floor/Wallpaper tools to Demolish / Remove / Strip. 1.91's buy
    /// tool also reads it on each of its handlers (`0x485a43`) for the
    /// door/window drag (`wall_sale`): with a door or window in hand, the
    /// move marks the wall object under the pointer instead, and a
    /// Control-click sells it.
    ctrl_held: bool,
    /// The door/window drag's mark at the last move: the object in hand it
    /// was made for, and the wall object found (`0x486d95(id, 1)`), if any.
    /// None after an ordinary move.
    wall_sale_mark: Option<(u16, Option<u16>)>,
    /// Active Build Mode `"Wall Cursor"` (`0x00000439`) when the Wall or
    /// Wallpaper tool is active.
    wall_cursor: Option<WallCursor>,
    /// Active Build Mode drag operation (Wall, Floor, Wallpaper, Terrain, Water, or Pool).
    build_drag: Option<BuildDrag>,
    /// Temporary rendered lot shape showing live Build Mode drag/Shift preview.
    build_preview_shape: Option<sims_render::Lot>,
    /// Baseline roof state parsed from the house's `HOUS 0` chunk (`RoofState::from_house_view`).
    base_roof: RoofState,
    /// Lazily loaded `GameData/Roofs/` texture catalog for isometric roof previews.
    roof_catalog: Option<RoofCatalog>,
    /// Whether the Camera Roof preview toggle (`UiCamera::Roof`) is active.
    roof_view: bool,
    /// Active Terrain tool hover/drag overlay rendered by `sims_render::build_preview`.
    terrain_hover_overlay: Option<TerrainOverlay>,
    /// Active Water / Pool tool hover/drag overlay rendered by `sims_render::build_preview`.
    water_hover_overlay: Option<WaterOverlay>,
    /// Travel / community-lot Shop, Wardrobe, Pet Adoption & Magic Vendor picker.
    shop_dialog: ShopPickerDialog,
    shop_art: Option<Art>,
    shop_strings: Option<ShopStrings>,
    shop_snapshot: Option<ShopSnapshot>,
    shop_preview_assets: Option<sims_people::Assets>,
    shop_preview_yaw_deg: i16,
    shop_preview_body: Option<(String, sims_people::appearance::Body)>,
    shop_preview_targets: BTreeMap<String, ShopPreviewTarget>,
    purchased_shop_items: BTreeSet<String>,
    /// Native paginated Spellbook (kind 12) & Cookbook (kind 15) reference modal.
    book_dialog: ReferenceBookDialog,
    help_dialog: Option<sims_ui::help::HelpDialog>,
    /// The Budget dialog while it is open (built anew each time, as the
    /// original's `0x53a757` does), with its art and strings, read once.
    budget_dialog: Option<sims_ui::budget::BudgetDialog>,
    budget_art: Option<Art>,
    budget_strings: Option<sims_ui::budget::Strings>,
    edit_bio_dialog: Option<(u32, sims_ui::edit_bio::Editor)>,
    edit_bio_art: Option<Art>,
    bio_store: Option<edit_bio_dialog::BioStore>,
    pending_bio_edit: Option<edit_bio_dialog::BioEdit>,
    /// The event owner's icon (`cTutorialIcon`): what it last loaded.
    event_icon: event_icon::EventIcon,
    /// Special Effect's presentation: the picture-in-picture window and
    /// the snapshots asked for and taken.
    effects: special_effect::Effects,
    book_art: Option<Art>,
    book_strings: Option<BookStrings>,
    book_snapshot: Option<ReferenceBookSnapshot>,
    /// Native `cWinPhoneBook` (`phonebookbkg.bmp` `80`, `phoneicon.bmp` `81`) modal
    /// for `Dialog` kind 10 (`CallNeighbor`).
    phonebook_dialog: PhoneBookDialog,
    phonebook_art: Option<Art>,
    phonebook_strings: Option<PhoneBookStrings>,
    phonebook_snapshot: Option<PhoneBookSnapshot>,
    /// Real graphical destination map picker for VM special lot pickers
    /// (`Dialog` kinds `5, 7, 8, 11, 13`: Downtown, Vacation, Old Town,
    /// Studio Town, Magic Town).
    destination_picker: Option<DestinationMapPicker>,
    /// The title and body of the notice the picker's map opened for a lot
    /// the trip cannot go to ([`Game::open_picker_notice`]), while it may
    /// still be up: closing the picker closes it too.
    picker_refusal: Option<(String, String)>,
    destination_picker_assets: Option<DestinationPickerAssets>,
    /// Neighborhood slot (`1..=8`) owning this lot, used to load the matching
    /// graphical destination map when a special lot picker opens.
    neighborhood_slot: u8,
    /// Currently presented VM special panel (`Dialog` kinds `5..=15`), if any.
    active_special_panel: Option<ActiveSpecialPanel>,
    /// Co-op special-panel dialog ID already answered locally plus pump count
    /// elapsed since submission; cleared when the lockstep commit resolves or
    /// rejects the panel, or after a bounded retry wait if host ingress drops
    /// the command.
    submitted_coop_special_panel: Option<(NetDialogId, u32)>,
    /// `(mode, tick)` of the most recent local `NetCommand::SetMode`
    /// successfully submitted in the active co-op session (reset to `None` on
    /// snapshot restore/leave). Used only to deduplicate repeated same-mode
    /// panel/sort toggles within the same lockstep tick so tapping F1/F2/F3 in
    /// place does not fill the command queue while still allowing a retry on
    /// the next tick if a peer reversal was dropped by full host ingress.
    coop_last_submitted_mode: Option<(NetPlayerMode, sims_net::Tick)>,
    /// Lazily cached native ordered wardrobe (`ImportWardrobe`) matching
    /// `sims-vm` pet/human skin indices for special pickers (kinds 6, 9, 14).
    ordered_wardrobe: Option<sims_content::ImportWardrobe>,
    /// Destination lot chosen via a VM special lot picker (`5, 7, 8, 11, 13`).
    /// The pick does not travel: the script asks for the trip with Generic
    /// Sims Call 17 ([`Game::trip_request`]), and the shell reads the picker
    /// for how the trip goes.
    pending_travel_lot: Option<(SpecialPanelRequest, u32)>,
    /// Active full-screen `cWinPictureSplashDialog` (`0x66d074`, `0x4fc416`),
    /// dismissed by Generic Sims Call 3 (`UiEffectEvent::DismissTravelSplash`,
    /// `0x44fb41` → `0x4fc3ca`) or safe fallback guards.
    travel_splash: Option<TravelSplashState>,
    /// Whether the clock was set since the sound feed last looked
    /// ([`Game::take_clock_set`]).
    clock_set: bool,
    /// Dynamically loaded `UIGraphics` splash bitmap art for `travel_splash`.
    travel_splash_art: Option<Art>,
    /// Neighborhood / destination lot metadata passed by `NeighborhoodShell`
    /// (populated lazily from `Install` on standalone launches).
    special_lot_catalog: Vec<SpecialLotEntry>,
    /// Tracks whether temporal UI animations were running on the previous tick
    /// so crossing settlement always emits one final landed redraw frame.
    ui_animating_prev: bool,
    /// Pending Simlish voice requests to be drained by `sound::Feed::update`.
    voice_inputs: VecDeque<sound::Input>,
    /// The time the window has passed in, in microseconds: the clock
    /// that spins the plumb bob and drives the pause button's 500 ms blink.
    clock_us: u64,
    /// `clock_us` when the frame was last drawn.
    drawn_us: u64,
    /// Whether the Live-mode pause button's blink phase flipped since the
    /// last frame was drawn.
    blink_dirty: bool,
    /// Whether the lot has unsaved changes (`[app + 0xf7]`, checked by Quit at
    /// `0x516809` and Neighborhood at `0x5170ff`).
    dirty: bool,
    /// When the player chooses No on an edit-mode Save Card during Quit
    /// (`0x51682c..0x516852`), `dirty` is cleared temporarily for the follow-up
    /// `ConfirmQuit` prompt and restored if the player declines to quit.
    restore_dirty_on_quit_cancel: bool,
    /// Status note to append after a follow-up host save succeeds (used by
    /// Neighborhood and Reset Tutorial save-before-action flows so `save_to`
    /// does not overwrite the unported-action note).
    pending_after_save_note: Option<&'static str>,
    /// Optional follow-up Options dialog opened automatically once an active
    /// `OptionsDialog::Notice` is dismissed (used to chain a Save & Quit write
    /// failure notice into `OptionsDialog::ConfirmSaveBeforeQuit`).
    pending_after_notice: Option<OptionsDialog>,
    /// Whether the lot is open in neighborhood edit mode (`[lot + 0x50] == 1`,
    /// `0x4f1b5f..0x4f1be5`, `0x4f24b5`, `0x4f24d9`, `0x517c21`). Enabled when
    /// opening any vacant zoned lot or a lot with `global[32] == 1`.
    edit_mode: bool,
    /// Exact fixed-point sub-pixel remainder in `1 / 16_000_000_000` px units
    /// carried across `edge_scroll` ticks so straight-edge (`562.5` px/s,
    /// `0x4d499d`, `0x4d4a06`, `0x4d4839`, `0x4d4946`) and corner-capped
    /// (`0x4d4ab5`) scroll speeds are completely independent of event-loop
    /// wakeup splitting. `None` while the pointer is not scrolling the
    /// view: the original's scroll mode (`[+4]`), whose start ends the
    /// follow (`0x4d53f7`).
    edge_scroll_rem: Option<[i128; 2]>,
    canvas: Canvas,
    lot_cache: sims_render::LotCache,
    /// The pointed object and what moves for now, kept from frame to
    /// frame ([`highlights::FrameHighlights`]).
    highlights: highlights::FrameHighlights,
    /// The camera the frame last drawn was drawn through, the depth its
    /// lot left before anything else was drawn, and its IDs once its
    /// people were drawn, before the objects holding them: what the
    /// pointer picks from ([`Game::under`]).
    drawn_camera: Camera,
    /// The lot's shape the frame last drawn was drawn from, kept here only
    /// once `lot_shape` was replaced after that draw (a terrain edit, a
    /// tick's lights, a restore): the ground point under a pixel without
    /// depth reads the terrain the frame shows ([`Game::under`]).
    drawn_shape: Option<sims_render::Lot>,
    /// Fallback lot depth buffer used only when `lot_depth_from_cache` is
    /// false (uncached/zero-area canvas or after `clear_lot_cache()`). On
    /// normal cached draws, [`Game::under`] borrows `&[u16]` directly from
    /// [`LotCache::last_lot_depth`](sims_render::LotCache::last_lot_depth) with zero per-frame copy.
    lot_depth: Vec<u16>,
    lot_depth_from_cache: bool,
    /// The depth the moving 2D sprite pass left over the lot's in the frame
    /// last drawn, which [`Game::under`] reads over `lot_depth` as the
    /// original's pick reads its working buffer (`0x4a97c3`).
    moving_depth: crate::pick::MovingDepth,
    /// The shadow depth buffer tracked through the moving pass (and read
    /// by the full-view censor), kept between frames for its allocation.
    moving_shadow_buf: Vec<u16>,
    people_ids: sims_render::Ids,
    /// Reusable per-frame tight bounding rects `[x0, y0, x1, y1)` written by
    /// `People::draw_in_viewport_tracked` (used for sparse `people_ids` capture
    /// and safe partial-damage presentation).
    people_rects: Vec<sims_render::canvas::Rect>,
    /// Dynamic rects (`people_rects` + any `draw_held` rects) from the last
    /// completed `Game::draw`.
    prev_dynamic_rects: Vec<sims_render::canvas::Rect>,
    /// Dirty rects written on top of `self.canvas` after `LotCache` during the
    /// last clean Live-mode frame, or `None` when the next Tier-2 hit must
    /// perform a full-canvas restore.
    prev_lot_restore_dirty: Option<LotRestoreDirty>,
    /// Key describing all non-people inputs to `Game::draw` for proving that a
    /// steady-state Tier-2 frame only changed pixels inside
    /// `prev_dynamic_rects ∪ cur_dynamic_rects`.
    prev_steady_key: Option<SteadyFrameKey>,
    /// Accumulated canvas-space damage rects since the last successful window
    /// present, or `None` when a full blit/present is required.
    present_damage: Option<Vec<sims_render::canvas::Rect>>,
    /// Explicit override enabling 400 ms pie-menu animations even at `clock_us == 0`.
    /// Also enabled automatically whenever `clock_us > 0` (live window / `advance`).
    pie_animations: bool,
    /// When `true` (`--debug`), draws the maroon top diagnostic/status banner
    /// and logs diagnostic notes to stderr. Defaults to `false`.
    debug: bool,
    /// Last diagnostic note logged to stderr while `debug` is enabled.
    last_debug_logged_note: Option<String>,
    /// Explicit override enabling smooth camera pan interpolation on portrait
    /// centring even at `clock_us == 0`. Enabled automatically when `clock_us > 0`.
    smooth_camera_pan: bool,
    /// Active smooth camera pan toward a Sim's centred origin, if any.
    camera_pan: Option<CameraPan>,
    /// The person the camera follows (`[0x6f6bac]`, set by `0x586db2`),
    /// whose portrait shows the follow marker.
    followed: Option<u16>,
    /// Set whenever `step_camera_pan` advances the camera origin, consumed by
    /// the desktop host loop so the final landing frame always redraws.
    camera_pan_moved: bool,
    /// Classic cheat console toggles (`map_edit`, `autonomy`, `sim_speed`).
    /// (`move_objects` is stored natively on `self.lot`.)
    cheat_map_edit: bool,
    cheat_autonomy: Option<u8>,
    cheat_sim_speed: Option<i16>,
    /// True once `Lot::restore` cleared `neighborhood_origin` (after loading a save
    /// slot or applying a world-mutating cheat), signaling `NeighborhoodShell` to
    /// write back via fenced `StoredNeighborhood::write_back_world`.
    world_mutated_via_restore: bool,
    /// Monotonic counter bumped whenever `Game::restore` resets `self.errors`
    /// and live lot state, so `App` resets its error-log index and audio feed.
    restore_generation: u64,
    /// The [`Self::restore_generation`] a restore through the lot clear
    /// last left ([`Game::restored_in_place`]).
    lot_clear_generation: Option<u64>,
    /// `restore_generation` of the frame last drawn into `lot_depth`,
    /// `people_ids`, and `canvas` object IDs.
    drawn_restore_generation: u64,
    /// True after a right-click camera drag ends while the final pan's hit
    /// buffers have not yet been drawn, preventing an immediate pre-redraw
    /// left-click from picking against the pre-pan frame.
    drag_pan_unrendered: bool,
    /// Authoritative frame draw schedule configured when this lot booted.
    frames: Frames,
    /// Live co-op multiplayer session controller (`Idle` in single-player).
    coop: CoopController,
    /// Host / Join co-op lobby modal dialog (`sims_ui::coop::CoopLobbyDialog`).
    coop_lobby: CoopLobbyDialog,
    /// Lazily loaded 9-slice / button art for the co-op lobby and HUD overlay.
    coop_art: Option<Art>,
    /// Local player display name used when hosting or joining co-op.
    coop_player_name: String,
    /// `iroh` binding mode for co-op sessions (`P2pDefault` or `Loopback`).
    coop_iroh_config: IrohConfig,
    /// Set by `NeighborhoodShell` while on an away-from-home travel visit or
    /// destination edit lot so v1 home-lot co-op refuses cleanly.
    coop_travel_blocked: bool,
    /// Latched `true` once this `Game` joins as a co-op peer or restores a
    /// remote host's `"SCOP"` v2 snapshot. Stays `true` even after disconnect
    /// so a remote host's world can NEVER overwrite local saves or autosaves.
    coop_remote_world: bool,
    /// Compact quick-action buttons rendered beneath `CoopHudOverlay` (`Co-op` / `Copy` / `Leave`).
    coop_overlay_buttons: CoopOverlayButtons,
    /// Local-only Buy/Move placement preview in co-op mode (never mutates `self.lot.world()`).
    coop_buy_preview: Option<CoopBuyPreview>,
    /// Monotonic counter bumped on world-mutating operations so
    /// [`sound::Feed::update`] can dirty-gate `Snapshot` rebuilds in O(1).
    world_sound_rev: u64,
    /// `true` when running a clean-room standalone `open-pack/` lot with zero
    /// commercial EA/Maxis assets (uses 2D sprite Sim rendering and procedural
    /// UI art instead of commercial 3D `.skn`/`.cmx` meshes).
    open_pack_mode: bool,
    /// Keeps the compiled `open-pack/` temporary staging directory alive for
    /// the lifetime of this [`Game`].
    _open_pack_staging: Option<crate::open_pack::OpenPackStagingDir>,
    /// Synthesized PCM WAV sound bank from `open-pack/` (for `Mixer::open_pack`).
    open_pack_wavs: Option<BTreeMap<String, Vec<u8>>>,
    /// Stable save slot key derived from the source `open-pack/` directory and
    /// lot manifest (never from the temporary staging directory).
    open_pack_save_slot: Option<String>,
}

mod book_dialog;
mod budget_dialog;
mod build_mode;
mod buy_mode;
mod commands;
mod coop_shell;
mod dialogs;
mod drawing;
pub(crate) mod edit_bio_dialog;
mod event_icon;
mod special_effect;
pub use special_effect::{AutoSnapshot, SNAPSHOT_SOUND};
mod help_dialog;
mod highlights;
mod opening;
mod picker_notice;
mod pointer;
mod shell_state;
mod shop_dialog;
mod special_panels;
mod ticking;
mod tool_sounds;
mod try_on;
mod wall_sale;

#[cfg(test)]
mod tests;
