//! The HUD's state: the `Hud` type and its parts, the sounds it plays, the data it loads once
//! and what it shares across lot loads.

use super::*;

/// The status line's font size and colors.
pub(super) const STATUS_SIZE: u8 = 10;

pub(super) const STATUS_TEXT: [u8; 3] = [255, 255, 255];

pub(super) const STATUS_BACK: [u8; 3] = [96, 24, 24];

/// The object the interface's own sounds are played for (0x4cb171).
pub const INTERFACE: i16 = -4;

/// What a press on an action's icon plays when it counts, and when it
/// does not or is a pet's (0x4cb16e).
pub const QUEUE_DELETE: &str = "UI_queue_delete";

pub const ERROR: &str = "UI_error";

/// A press on a portrait (0x4cfa51).
pub const CLICK: &str = "UI_click";

/// A help balloon opening or closing (0x50fa95, 0x50fb7f), the panel
/// expanding (`0x4cfca6`) or a catalog popup going up (`0x5083e3`).
pub const WHOOSH: &str = "UI_whoosh";

/// A pie pick the simulation took (`0x4d2cf5`, from `0x48de12`), and a new
/// icon in the action queue (`0x4d2d9c`, from `0x4d2aae`).
pub const QUEUED: &str = "UI_queued";

/// The pie menu's own sounds, gated by its `+0x17c` (1 from `0x5ea380`):
/// the menu shows (`0x5eba1b`, vtable `+0x254`).
pub const PIE_APPEAR: &str = sims_ui::pie::SOUNDS[0];

/// The highlighted entry changes to another entry (`0x5eb598`).
pub const PIE_HIGHLIGHT: &str = sims_ui::pie::SOUNDS[1];

/// A press on the menu while an entry is highlighted (`0x5eb426`).
pub const PIE_SELECT: &str = sims_ui::pie::SOUNDS[2];

/// How long a limited interface sound keeps from playing again after it
/// played (`0x492a72`: `[0x6e54e0] > last + 0x190`).
pub const LIMIT_MS: u64 = 400;

/// Selling an object with nonzero refund (`0x487e18` → `0x492ad4`).
pub const MONEYBACK: &str = "UI_moneyback";

/// Played after a paid Buy Mode placement (`0x492aa3`, `0x6c60f0`).
pub const BUY_MONEYBACK: &str = "UI_buy_moneyback";

/// Played on releasing a valid new Buy-catalog object (`0x48652b`,
/// `0x6c5ec8`).
pub const OBJECT_PLACE: &str = "UI_object_place";

/// Disposing of a zero-value object (`0x487e18` → `0x492b05`).
pub const ARCHTOOL_DELETE: &str = "UI_archtool_delete";

/// Build Mode drag tool press (`0x48b000`, `0x488800`, `0x48a100`).
pub const BLD_DRAG_DOWN: &str = "UI_bld_dragtool_mousedown";

/// Build Mode drag tool commit (`0x48b550`, `0x488a80`, `0x48a480`).
pub const BLD_DRAG_UP: &str = "UI_bld_dragtool_mouseup";

/// The held object turns to face the pointer dragged past 6 px
/// (`0x485dd7` → `0x492b36`, `0x6c6128`).
pub const OBJECT_ROTATE: &str = "UI_object_rotate";

/// The Level tool flattened the ground (`0x485050`, `0x6c5e38`).
pub const TERRAIN_LEVEL: &str = "Ui_terrain_level";

/// A Raise or Lower step raised the ground (`0x491f79`, `[esi+0x54] > 0`,
/// `0x6c6098`).
pub const TERRAIN_RAISE: &str = "Ui_terrain_raise";

/// A Raise or Lower step lowered the ground (`0x491f80`, `0x6c6084`).
pub const TERRAIN_LOWER: &str = "Ui_terrain_lower";

/// Keyboard keys handled by native modal dialogs (`cTSWinGenDlg::OnKeyDown` /
/// `OnChar` at `0x5e5b3b..0x5e5bfd`, `0x6d7530`, plus Tab on multi-field cards).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogKey {
    /// Enter (`0x0d`): activates the primary/default button (button 0).
    Enter,
    /// Escape (`0x1b`): activates the cancel button (last button on confirmations,
    /// or Cancel on multi-button entry cards).
    Escape,
    /// Tab: cycles keyboard focus between Lot Name and Lot Description on the
    /// edit-mode Save Card.
    Tab,
    /// Printable character: matches localized Yes/No shortcut letters on
    /// confirmation dialogs (`STR# 142[3]` / `STR# 142[4]`, `0x5e5b80..0x5e5bfd`).
    Char(char),
}

/// Which native Options confirmation dialog is currently open (`0x516809`,
/// `0x516874`, `0x5170f0`, `0x517c03 -> 0x50d68a`, `0x4f290d`, `0x4f1a11`,
/// `0x4f25b4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionsDialog {
    /// Edit-mode Save card (`0x516874 -> 0x517c03(0)` when `[lot + 0x50] == 1`):
    /// `PopupInfoTiles.bmp` (3008) + `SAVE_CARD` (4994) + OK.
    SaveCardSave,
    /// Edit-mode dirty Quit card (`0x516815 -> 0x517c03(1)`):
    /// `PopupInfoTiles.bmp` (3008) + `SAVE_CARD` (4994) + Yes/No/Cancel.
    SaveCardQuit,
    /// Edit-mode dirty Neighborhood card (`0x51710c -> 0x517c03(1)`):
    /// `PopupInfoTiles.bmp` (3008) + `SAVE_CARD` (4994) + Yes/No/Cancel.
    SaveCardNeighborhood,
    /// Clean or non-savable Quit confirmation (`0x4f29f1..0x4f2a7a`):
    /// `STR# 153[1..2]` (`confirm_quit`) + Yes/No.
    ConfirmQuit,
    /// Dirty savable Quit confirmation (`0x4f298e..0x4f29be`):
    /// `STR# 153[5..6]` (`confirm_save_before_quit`) + Yes/No/Cancel.
    ConfirmSaveBeforeQuit,
    /// Dirty savable Neighborhood confirmation (`0x51712d -> 0x4f1a11`):
    /// `STR# 153[3..4]` (`confirm_save`) + Yes/No/Cancel.
    ConfirmSaveBeforeNeighborhood,
    /// Reset Tutorial confirmation (`0x4f25b4`):
    /// `STR# 153[7..8]` (`confirm_reset_tutorial`) + Yes/No.
    ConfirmResetTutorial,
    /// Edit-mode dirty Reset Tutorial card (`0x4f25ea -> 0x4f1a11 -> 0x517c03(1)`):
    /// `PopupInfoTiles.bmp` (3008) + `SAVE_CARD` (4994) + Yes/No/Cancel.
    SaveCardResetTutorial,
    /// Dirty savable Reset Tutorial confirmation (`0x4f25ea -> 0x4f1a11`):
    /// `STR# 153[3..4]` (`confirm_save`) + Yes/No/Cancel.
    ConfirmSaveBeforeResetTutorial,
    /// Genuine user-facing error or confirmation notice (`cTSWinMsgBox` + OK).
    Notice,
    /// Inline reference book modal (`Dialog` kind 12 Spellbook or kind 15 Cookbook,
    /// `0x4518e2`/`0x451946 -> 0x5107dc`), dismissed with OK / Enter / Escape.
    SpecialBook,
}

/// Duration in milliseconds for native modal dialog fade-in (`cTSWinFade`,
/// `0x5e8c93..0x5e8e10`).
pub const DIALOG_FADE_DURATION_MS: u32 = 200;

/// A family portrait's armed tip timer (`0x5e4510`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PortraitTip {
    /// The person whose portrait was pressed.
    pub(super) object: u16,
    /// Where the pointer was: the press's point, or the move's that
    /// queued a swap. The tip opens only while the pointer, or this point
    /// if no move was seen, is still on the portrait.
    pub(super) point: [i32; 2],
    /// The presentation clock at the press: the first clock after it
    /// ([`Hud::set_clock_us`]), since the one before can be an idle
    /// wakeup's, long stale.
    pub(super) armed_us: Option<u64>,
    /// Due at the next layout: the pointer moved to another portrait while
    /// a portrait's balloon was shown.
    pub(super) now: bool,
}

/// How long after the press a tip opens (`[0x6d7520]`, set at
/// `0x4e62b7`): 250 ms with `quick_tips` on, 333 ms otherwise.
pub(super) fn tip_delay_us(quick_tips: bool) -> u64 {
    if quick_tips { 250_000 } else { 333_000 }
}

/// The HUD state snapshot that a pre-tick [`Hud::prepare_needs_trend_pass`]
/// (or [`Hud::interface_update`]) ran under. If interactive input changes
/// mode, panel, selected Sim, or `DoModal` state before the pass's draw runs,
/// `step_needs_trend` sees the mismatch and runs `update_needs_trend` with the
/// updated state so mode transitions (`NeedsTrend::live`) and re-pointing are
/// never skipped or deferred.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct PreparedNeedsPass {
    pub(super) mode: Mode,
    pub(super) panel: Option<UiPanel>,
    pub(super) selected: Option<u16>,
    pub(super) do_modal: bool,
}

pub struct Hud {
    pub art: Art,
    pub(super) faces: Faces,
    /// Boot-time faces/names snapshot, restored before re-applying saved
    /// runtime character names on [`Game::restore`](crate::Game::restore).
    pub(super) boot_faces: Faces,
    /// The catalog pictures of the object types the queue has shown.
    pub(super) thumbnails: Thumbnails,
    /// What could not be read while drawing, until the game takes it.
    pub(super) problems: Vec<String>,
    /// The careers of `work.iff`, for what the job panel shows the next
    /// level needs and for Child Report Card grade strings.
    pub(super) careers: Careers,
    /// Superstar fame progression data (`GameData/fame.iff`).
    pub(super) fame: Fame,
    /// The curves and constants the house panel's ratings are worked out
    /// with.
    pub(super) house: house::Tuning,
    /// Which of the lot's object types the Upkeep rating counts, read as
    /// they show up while the house panel shows.
    pub(super) kinds: house::Kinds,
    /// What the relationship panel needs from outside the world: the
    /// autonomy tuning's friendship threshold (0x6c4398) for its
    /// smileys, the neighborhood's characters, and the Superstar pack.
    pub(super) known: Acquaintances,
    /// The UI archive, for a dialog's named icon outside `art`.
    pub(super) ui: Option<UiGraphics>,
    pub(super) labels: Labels,
    /// The help balloons' texts.
    pub(super) texts: Texts,
    /// The Options panel's coordinates, labels, and confirmation strings
    /// (`GameData/UIText.iff STR# 145` & `153`).
    pub(super) options_texts: OptionsTexts,
    /// The household's member GUIDs, in the neighborhood's order.
    pub(super) members: Vec<u32>,
    pub controls: Controls,
    pub(super) items: Vec<Item>,
    /// The dialog the world waits on, and the record it was read from
    /// (its caller and the operands), so it is read once.
    pub(super) message: Option<(Message, (u16, [u8; 8]))>,
    /// A UI-owned modal confirmation dialog (e.g. Save / Neighborhood / Quit /
    /// Reset Tutorial from Options mode), shown using the same native
    /// `cTSWinMsgBox` chrome (`PopupInfoTiles.bmp` 3008).
    pub(super) ui_dialog: Option<(OptionsDialog, Message)>,
    /// Interactive state (focus, caret, 500 ms blink, pressed button) of the
    /// active modal dialog.
    pub(super) dialog_state: DialogState,
    /// The press held now landed on a non-modal dialog
    /// ([`Hud::take_non_modal_press`]): its release is the dialog's too.
    pub(super) non_modal_press: bool,
    /// Whether Shift is held, so a press in a dialog's text field extends
    /// its selection (`0x5f2522`).
    pub(super) shift_held: bool,
    /// The simulation dialog's 40 s auto-answer timer (`0x436c89`), and
    /// the answer it gives when it runs out.
    pub(super) auto_answer: AutoAnswer,
    pub(super) auto_answer_status: Option<u8>,
    /// A key's press of the simulation dialog's button, answered when its
    /// 200 ms timer fires ([`Hud::take_key_answer`]).
    pub(super) key_press: Option<KeyPress>,
    /// Each non-modal dialog still shown, read at the end of the update
    /// that showed it, while its caller's frame (and so its `$Local`
    /// text) was still there: one queued behind another keeps its text.
    /// Stores the `dialog_context_rev` and captured caller frame so a later
    /// `sync_character_names` (e.g. in co-op) only refreshes when the caller
    /// is still in that exact same frame.
    pub(super) non_modal_read: Vec<CapturedNonModal>,
    /// Revision incremented whenever committed runtime character names or
    /// neighborhood families change, invalidating stale cached dialog text.
    pub(super) dialog_context_rev: u64,
    /// Last complete committed `lot.character_names()` map synced into `faces`,
    /// so world replacements that drop names reset `faces` back to `boot_faces`.
    pub(super) synced_character_names: std::collections::BTreeMap<u32, String>,
    /// `(dialog_context_rev, asking_character_names)` used when `message` was
    /// last formatted, preventing a same-key early return from keeping stale
    /// pre-sync / pre-`Asking` names (such as co-op modal open before draw).
    pub(super) message_names_key: (u64, std::collections::BTreeMap<u32, String>),
    pub(super) dialog: Option<dialog::Layout>,
    /// The view size `dialog` was last laid out for, so a dialog shown
    /// between draws is laid out at once and its rect and buttons are the
    /// new widget's, not the one it replaced (`0x437058`).
    pub(super) dialog_view_size: Option<[i32; 2]>,
    /// The event owner's icon's remembered rect (`+0x10c`, read by
    /// `0x4ff7fa`): where the last anchored dialog stood when it was
    /// closed (`0x437058` → `0x4ff7d7`) or answered (`0x4370be` →
    /// `0x4ffa53`). None is the constructor's −1 rect (`0x4ff6fe`), so an
    /// anchored dialog is put by the icon's home. `0x4ffd1d` empties it
    /// on a new event owner (signal 0x107) and a house load (0xf6).
    pub(crate) dialog_anchor: Option<sims_ui::frame::Rect>,
    /// The event owner as the last dialog read found it, so a change of
    /// owner (signal 0x107) empties [`Hud::dialog_anchor`].
    pub(super) anchor_owner: u16,
    /// The dialogs (caller and operands) of an event owner given up.
    /// `0x444bc8` closes them before the new owner's reset, so they keep
    /// no rect after it; the VM leaves their records, and when they go
    /// they leave [`Hud::dialog_anchor`] as it is.
    pub(super) closed_by_owner_change: Vec<(u16, [u8; 8])>,
    /// Where the anchored simulation dialog stood when a UI dialog opened
    /// over it. It stays there under the cover, so that rect is the one
    /// remembered if it goes while covered.
    pub(super) covered_dialog_rect: Option<sims_ui::frame::Rect>,
    /// Active Sound volume slider being dragged (`0x5f6245..0x5f6336`).
    pub(super) dragging_slider: Option<VolumeChannel>,
    /// Options action button (`Save` / `Neighborhood` / `Quit` / `Reset Tutorial`)
    /// currently held down for mouse-up dispatch (`0x514170..0x514176`,
    /// `0x5e45d2..0x5e45f3`). Hit-tested against its live layout rectangle on
    /// release so a mid-press resize cannot fire an unhovered button.
    pub(super) pressed_options_action: Option<OptionsAction>,
    /// Whether the Options-strip "Saves" (Load / Manage Saves) button is currently pressed.
    pub(super) pressed_saves_button: bool,
    /// Last laid-out screen rect of the Options-strip "Saves" button (present only
    /// while `Mode::Options` is expanded).
    pub(super) saves_button_rect: Option<Rect>,
    /// Whether the Options-strip "Co-op" multiplayer button is currently pressed.
    pub(super) pressed_coop_button: bool,
    /// Last laid-out screen rect of the Options-strip "Co-op" button (present only
    /// while `Mode::Options` is expanded).
    pub(super) coop_button_rect: Option<Rect>,
    /// Whether the Camera subpanel's Photo Album action (`CamViewAlbum`, `1105`)
    /// is enabled (true in `NeighborhoodShell` lots, false in standalone launches).
    pub(super) album_button_enabled: bool,
    /// Whether the native Complete Collection Camera subpanel (`cWinCamera`)
    /// is currently toggled open inside the bottom panel strip (`x >= hud::CLUSTER[0]`).
    pub(super) camera_strip_open: bool,
    /// Native `cWinCamera` interactive controller (`sims_ui::camera::CameraPanel`).
    pub(super) camera_panel: CameraPanel,
    /// Snapshot size, JPEG quality, custom dimensions, album availability, and Quick Tips state.
    pub(super) camera_state: CameraState,
    /// Localized coordinates, tooltips, and Quick Tips help balloons from `UIText.iff STR# 140`.
    pub(super) camera_strings: CameraStrings,
    /// Last laid-out native `CameraLayout` while Camera Mode is open.
    pub(super) camera_layout: Option<CameraLayout>,
    /// Last laid-out bounding rect of the Camera subpanel strip when open.
    pub(super) camera_strip_rect: Option<Rect>,
    /// Whether the Roof camera toggle (`Camera::Roof`) is active.
    pub(super) roof_view: bool,
    /// Classic Sims 1 top-left cheat console (`Ctrl+Shift+C` / `Cmd+Shift+C`).
    pub cheat_console: CheatConsole,
    /// The pie menu, while one is open.
    pub menu: Option<Menu>,
    /// The status band across the top, as last drawn.
    pub(super) band: Option<Rect>,
    /// The selected Sim's actions, as last drawn.
    pub(super) queue: Queue,
    /// The action numbers whose icons the queue showed when it was last
    /// drawn, in Live Mode: the icons `UI_queued` has played for.
    pub(super) queue_shown: std::collections::BTreeSet<i32>,
    /// The actions whose icons were pressed while they show.
    pub(super) pressed: Pressed,
    /// 500 ms action-queue icon slide-in & slot-shift animator (`cWinActionQueueIcon`).
    pub(super) queue_slide: QueueSlideState,
    /// Each queue icon's tooltip, set when the icon is made and never again
    /// (`0x4caaa3`; the refresh at `0x4d2b2c` cannot run).
    pub(super) queue_tooltips: QueueTooltips,
    /// Pending pie-menu screen click origin for newly queued icons `(person, click_pos, clock_us)`.
    pub(super) pending_queue_origin: Option<(Option<u16>, [i32; 2], u64)>,
    /// 250 ms fade-in / fade-out animator for the help balloon (`cWinBalloon`,
    /// Live and Options alike).
    pub(super) balloon_fade: BalloonFadeState,
    /// Most recently laid-out help balloon retained during 250 ms fade-out.
    pub(super) last_balloon: Option<FadingBalloon>,
    /// The co-op player's own selection the panel was last laid out for
    /// (`None`: the world's), so a press checks against what is shown.
    pub(super) drawn_selection: Option<Option<u16>>,
    /// The game's language byte (`[[0x6e48bc]+0x64]`), US English.
    pub(super) language: u8,
    /// Opacity fade-in state for native modal dialogs (`cTSWinFade`).
    pub(super) dialog_fade: DialogFadeState,
    /// Whether the game draws an overlay over the panel this frame that
    /// the dialog goes above (the destination picker, under the notice its
    /// map opens for a lot the trip cannot go to): the panel's own pass
    /// then leaves the dialog for [`Hud::draw_dialog_over`].
    pub(super) dialog_over_overlay: bool,
    /// Last presentation clock timestamp in microseconds (`0` for static/headless frames).
    pub(super) last_clock_us: u64,
    /// A family portrait's tip timer, armed by a press on it.
    pub(super) portrait_tip: Option<PortraitTip>,
    /// The portrait the last press landed on, for a Ctrl press's
    /// biography ([`Hud::pressed_portrait`]).
    pub(super) pressed_portrait: Option<u16>,
    /// The job as it stood when the open job gadget's balloon was
    /// pressed, which the balloon keeps showing (`0x530af1`).
    pub(super) job_help: Option<hud::JobHelpPress>,
    /// The live panel's need histories and trend arrows (`0x51ce79`,
    /// `0x513b41`, `0x50c2fa`), run on the presentation clock.
    pub(super) needs_trend: NeedsTrend,
    /// The interface's clock (`[0x6e54e0]`), which the needs panel's
    /// sampling and its arrows run on.
    pub(super) interface_clock: InterfaceClock,
    /// Whether the last frame drew the need bars (the Needs panel shown).
    pub(super) needs_trend_shown: bool,
    /// Whether the last drawn need bars were the pet set (`+0x134`).
    pub(super) needs_trend_pet: bool,
    /// The selection the live panel's last update ran for: the bars are
    /// pointed at it, so its arrows and meters are the only ones to show.
    pub(super) needs_trend_owner: Option<u16>,
    /// The selection the last timed frame's drawn arrows/meters belong to.
    pub(super) needs_trend_drawn_owner: Option<u16>,
    /// The arrows the last timed frame drew for the owner, which a still
    /// frame shows again while the bars show.
    pub(super) needs_trend_drawn: [Option<Arrows>; 8],
    /// The latched meter integers (`[esi + 0x194]`) the last timed frame drew
    /// for the owner, which a still frame shows again while the bars show.
    pub(super) needs_trend_meters_drawn: Option<[i32; 8]>,
    /// The HUD state under which `update_needs_trend` already ran ahead of
    /// this pass's lot updates (`0x604ae6` before `0x46d9d6`), so a matching
    /// draw step ticks the clock and draws without re-sampling the post-tick
    /// world.
    pub(super) needs_trend_pass_updated: Option<PreparedNeedsPass>,
    /// One-shot flag set before an internal redraw within the same
    /// [`Game::render`](crate::Game::render) call so the second draw reuses the first draw's
    /// arrows, latched meters, and interface clock without re-sampling or
    /// double-ticking.
    pub(super) needs_trend_reuse_redraw: bool,
    /// Whether a `Game`-level `cGZWinMgr::DoModal` window (`0x5dab4b`, such as
    /// Help Topics, a blocking simulation prompt, a special panel, or a shell
    /// modal) is currently open and skipping `0x604ae6` → `0x4ce390`.
    pub(super) external_modal: bool,
    /// Whether the lot has an active emergency on a suspended tick (e.g. a
    /// fire registered in the same tick that opened a blocking dialog before
    /// the rolled-back `world.fires` reflects it).
    pub(super) emergency_override: bool,
    /// The clock controls' shared 500 ms blink timer (`0x53b4b0..0x53b7e7`):
    /// state 2 blinks Pause (row 0 <-> row 1) and state 3 blinks Ultra
    /// (`selected` false <-> true) during idle speed when return speed != Ultra.
    pub(super) clock_blink: ClockBlink,
    /// The job panel's performance blink (`0x5306df`, `0x52c659`).
    pub(super) performance_blink: PerformanceBlink,
    /// The funds box's change flash (`0x53aeb4..0x53b03b`).
    pub(super) funds_flash: FundsFlash,
    /// What the live panel's selection hook last saw ([`Hud::sign_to_save`]).
    pub(super) sign_hook: SignHook,
    /// Last live-panel snapshot applied outside `cGZWinMgr::DoModal` (`0x5dab4b`),
    /// held across modal redraws so a background selection change does not
    /// rebind or dismiss an open balloon until the live-panel update resumes.
    pub(super) last_live_snapshot: Option<Snapshot>,
    /// Whether `last_live_snapshot` already had [`Snapshot::with_selected_fame`]
    /// applied, so switching to the Job tab right before a modal opens still
    /// enriches the held snapshot once without losing its frozen selection.
    pub(super) last_live_snapshot_has_fame: bool,
    /// Clipped screen-space write bounds recorded by `Frame::from_packed_tracked`
    /// during the most recent [`Hud::draw_for_lot_at_with_selection`] call, or
    /// `None` if tracking overflowed or the draw aborted early.
    pub(super) last_color_dirty_rects: Option<Vec<[i32; 4]>>,
    /// Open Relationships card relation captured outside `cGZWinMgr::DoModal`
    /// (`0x5dab4b`), pinned across modal redraws and resizes so width changes
    /// during `DoModal` never rebind or hide the held balloon.
    pub(super) modal_held_relation: Option<sims_ui::household::Relation>,
    /// Zodiac write resolved directly from the Relationships card hit by the
    /// most recent [`Hud::press`], consumed synchronously by `Game::command`
    /// (`0x51c0c5` / `0x51c0dd` -> `0x528c9c`).
    pub(super) pressed_relation_sign: Option<(u32, i16)>,
    /// The boxes shown over people, by person ([`Hud::show_overhead`]).
    pub(super) overheads: std::collections::BTreeMap<u16, Shown>,
    /// Active object/person headlines (skill-progress bars, thought/speech
    /// balloons) keyed by object ID ([`Hud::show_headline`]).
    pub(super) headlines: std::collections::BTreeMap<u16, ShownHeadline>,
    /// Native `[control_panel + 0x1ec]` idle-blink flag: set on `0x109(1)`
    /// (`0x46d7b5 -> 0x4f688e`), cleared on `0x109(0)` (`0x46d803`) or a
    /// Live-mode manual speed press (`0x53a5e3..0x53a6e1`), and preserved
    /// across scripted Special Effect `0x10c` speed resets
    /// (`0x4f6856..0x4f687a` -> `0x53b663..0x53b6ac`).
    pub(super) idle_speed: bool,
    /// The Buy Mode residential catalog, loaded lazily on first Buy Mode entry.
    pub(super) buy_catalog: Option<BuyCatalog>,
    /// Buy Mode popup rating labels (`GameData/UIText.iff STR# 160`, `0x508168`).
    pub(super) rating_labels: RatingLabels,
    /// Buy Mode sell prompt templates (`GameData/UIText.iff STR# 136`, `0x50a343`).
    pub(super) sell_labels: SellLabels,
    /// The Buy Mode category buttons' text (`GameData/UIText.iff` STR# 150,
    /// 200–207 and 210, 0x5057a2–0x5058cb), if `UIText.iff` has the tables.
    pub(super) category_labels: Option<BuyLabels>,
    /// The Buy Mode catalog strip state (sort, category, subcategory, page,
    /// selected GUID).
    pub buy_state: BuyState,
    /// The Buy Mode strip widgets and popup card as last laid out.
    pub(super) buy_layout: BuyLayout,
    /// Active `cWinDisposePopup` (`0x66b25c`) shown over either the Buy or
    /// Build Mode catalog strip while holding a picked-up existing lot object.
    pub(super) dispose_popup: Option<sims_ui::buy::SellPrompt>,
    /// Vertical slide-up animation state for `cWinDisposePopup`
    /// (`0x50cf8b..0x50d031`).
    pub(super) dispose_slide: sims_ui::buy::DisposeSlideState,
    /// Install handle retained for lazy Build Mode catalog loading.
    pub(super) install: Install,
    /// The Build Mode catalog, loaded lazily on first Build Mode entry.
    pub(super) build_catalog: Option<BuildCatalog>,
    /// Cached 45×45 surface swatch thumbnails for walls, floors, and wallpapers.
    pub(super) build_swatches: BuildSwatches,
    /// The Build Mode panel state (active tool, page, selected item).
    pub build_state: BuildState,
    /// The Build Mode strip widgets and popup card as last laid out.
    pub(super) build_layout: BuildLayout,
    /// Whether the last frame drawn showed the Build catalog's popup card
    /// (an entry's or a Roof control's), so the next frame that shows one
    /// whooshes only if this is false.
    pub(super) build_card_drawn: bool,
    /// Neighborhood families (`FAMI` / `FAMs`) cached for ordinary VM dialog
    /// `$Family` (`0x44c034`) and `$FamilyAssets:N` (`0x44bf66`) formatting.
    pub(super) families: std::collections::BTreeMap<i32, dialog::FamilyInfo>,
    /// The interface's sounds, until the game takes them.
    pub(super) sounds: Vec<SoundEvent>,
}

/// Install-only HUD assets (art, UI strings, options defaults) that depend
/// solely on [`Install`] and can be loaded in parallel with lot boot.
#[derive(Clone)]
pub(crate) struct HudStatic {
    pub(super) art: Art,
    /// The UI archive, for a dialog's named icon outside `art` (`gz N`).
    pub(super) ui: Option<UiGraphics>,
    pub(super) labels: Labels,
    pub(super) rating_labels: RatingLabels,
    pub(super) sell_labels: SellLabels,
    pub(super) category_labels: Option<BuyLabels>,
    pub(super) texts: Texts,
    pub(super) fame: Fame,
    pub(super) options_texts: OptionsTexts,
    pub(super) options_state: options::OptionsState,
    pub(super) camera_strings: CameraStrings,
}

impl HudStatic {
    pub(crate) fn load(install: &Install, pool: Arc<ArchivePool>) -> Result<Self, String> {
        let (art_res, text_res) = std::thread::scope(|scope| {
            let text_handle = scope.spawn(|| -> Result<_, String> {
                let labels = Labels::load(install).map_err(|e| e.to_string())?;
                let rating_labels = RatingLabels::load(install);
                let sell_labels = SellLabels::load(install);
                // Without the category tables the Buy buttons have no text.
                let category_labels = BuyLabels::load(install, US_ENGLISH).ok();
                // Without the balloons', options', or camera strings the HUD still opens with defaults.
                let texts = Texts::load(install).unwrap_or_default();
                let fame = Fame::load(install).unwrap_or_default();
                let options_texts = OptionsTexts::load(install).unwrap_or_default();
                let options_state =
                    options::OptionsState::load_install(install).unwrap_or_default();
                let camera_strings = CameraStrings::load(install, US_ENGLISH).unwrap_or_default();
                Ok((
                    labels,
                    rating_labels,
                    sell_labels,
                    category_labels,
                    texts,
                    fame,
                    options_texts,
                    options_state,
                    camera_strings,
                ))
            });
            let art_res = (|| -> Result<(Art, UiGraphics), String> {
                let ui = UiGraphics::open_with_pool(install, pool).map_err(|e| e.to_string())?;
                let resources: Vec<i32> = hud::RESOURCES
                    .iter()
                    .chain(&options::RESOURCES)
                    .chain(&dialog::RESOURCES)
                    .chain(&pie::RESOURCES)
                    .chain(&sims_ui::queue::RESOURCES)
                    .chain(&thumbnail::RESOURCES)
                    .copied()
                    .collect();
                let optional: Vec<i32> = hud::OPTIONAL_RESOURCES
                    .iter()
                    .chain(&options::HELP_RESOURCES)
                    .chain(&camera::RESOURCES)
                    .chain(&camera::HELP_RESOURCES)
                    .chain(&sims_ui::help::RESOURCES)
                    .chain(&sims_ui::pip::RESOURCES)
                    .chain(&[
                        options::id::SAVE_CARD,
                        sims_ui::neighborhood::art_id::POPUP_TILER,
                        sims_ui::album::CAM_VIEW_ALBUM,
                        sims_ui::tutorial::MARKER,
                    ])
                    .copied()
                    .chain(buy::resource_ids())
                    .chain(build::resource_ids())
                    .collect();
                Art::load_with_optional(&ui, US_ENGLISH, &resources, &optional)
                    .map(|art| (art, ui))
                    .map_err(|e| e.to_string())
            })();
            (
                art_res,
                text_handle.join().expect("hud text worker panicked"),
            )
        });
        let (art, ui) = art_res?;
        let (
            labels,
            rating_labels,
            sell_labels,
            category_labels,
            texts,
            fame,
            options_texts,
            options_state,
            camera_strings,
        ) = text_res?;
        Ok(Self {
            art,
            ui: Some(ui),
            labels,
            rating_labels,
            sell_labels,
            category_labels,
            texts,
            fame,
            options_texts,
            options_state,
            camera_strings,
        })
    }

    /// Clean-room procedural HUD chrome & defaults for standalone `open-pack/`
    /// mode (zero EA/Maxis `UIGraphics.far` or `UIText.iff` assets required).
    pub(crate) fn clean_room_procedural() -> Self {
        Self {
            art: Art::clean_room_procedural(),
            ui: None,
            labels: Labels::default(),
            rating_labels: RatingLabels::default(),
            sell_labels: SellLabels::default(),
            category_labels: None,
            texts: Texts::default(),
            fame: Fame::default(),
            options_texts: OptionsTexts::default(),
            options_state: options::OptionsState::default(),
            camera_strings: CameraStrings::default(),
        }
    }
}

/// Index/Catalog-dependent HUD tables (`work.iff` careers and house rating
/// tuning) that can be loaded in parallel with VM linking and animations.
#[derive(Clone)]
pub(crate) struct HudShared {
    pub(super) careers: Careers,
    pub(super) house: house::Tuning,
}

impl HudShared {
    pub(crate) fn load(
        index: &Index,
        catalog: &Catalog,
        pool: &ArchivePool,
    ) -> Result<Self, String> {
        let (careers_res, house_res) = std::thread::scope(|scope| {
            let house_handle = scope.spawn(|| {
                house::Tuning::load_with_pool(index, catalog, pool).map_err(|e| e.to_string())
            });
            let careers_res = Careers::load_with_pool(index, pool).map_err(|e| e.to_string());
            (
                careers_res,
                house_handle.join().expect("hud tuning worker panicked"),
            )
        });
        Ok(Self {
            careers: careers_res?,
            house: house_res?,
        })
    }
}
