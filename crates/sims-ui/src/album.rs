//! Household Photo Album / Family Storybook modal viewer & editor (`cWinPhotoAlbum`).
//!
//! Styled with Complete Collection 1.91's native 9-slice dialog chrome
//! (`PopupInfoTiles.bmp` `3008`, `WinBtn.bmp` `17`, `HotspotPopupTiler.TGA`
//! `5107`, `CamViewAlbum.bmp` `1105`) and `cTSWinTextEdit2` text inputs.
//!
//! All user-facing chrome strings can be loaded dynamically at runtime from
//! `GameData/UIText.iff` (`STR# 140` `cammodestrs`, `STR# 144`, the album table
//! 1.91 loads at `0x52a689`,
//! `STR# 142` `DefaultDialogButtons`, `STR# 154` `MiscStrings`) via
//! [`AlbumStrings::load_from_install`], with zero verbatim game prose embedded
//! in source.
//!
//! Like every other `sims-ui` screen, this module has zero persistence or
//! simulation coupling: callers pass a read-only [`AlbumSnapshot`] (ready for
//! REDB photo storage) and execute returned [`AlbumCommand`] values in
//! `sims-game`.
//!
//! Photos arrive only from Camera Mode, by clicking the lot (`cWinCamera`).
//! The album itself has no capture or blank-page button: `STR# 144` lists
//! only Done, Delete, First, Previous, Next and Last.
//!
//! The native layout has no thumbnail strip. The well between Previous and
//! Next holds the shown photo's caption, editable, and written back to the
//! photo on navigating and on Done (`cWinScrapbook`'s `+0xf8` text control).

use crate::art::Art;
use crate::dialog::{BACKGROUND, BUTTON, CARET_BLINK_US, draw_nine_slice};
use crate::font::Font;
use crate::frame::{Frame, Rect};
use crate::hud::rgb565;
use crate::neighborhood::{art_id::POPUP_TILER, draw_tooltip};
use crate::painting::draw_outline;
use crate::{Error, Result};
use sims_content::Install;
use sims_content::ui_graphics::UiGraphics;
use sims_formats::bitmap::Image;
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;

mod drawing;
mod input;
mod labels;
mod panel_layout;
mod state;
mod text;

pub use labels::AlbumStrings;
use text::{
    advance_chars, caption_visible_lines, draw_centered_text, draw_text, draw_text_clipped,
    font_line_height, locate_cursor, measure_text, next_char_boundary, prev_char_boundary,
    wrap_text_ranges,
};

/// `GameData/UIText.iff` string table for Camera Mode tooltips (`cammodestrs`).
pub const CAM_MODE_STRINGS: u16 = 140;
/// `GameData/UIText.iff` string table for the Photo Album: 1.91's
/// `cWinScrapbook` loads `STR# 144` (`0x52a689`), not the older `STR# 141`
/// `scrapbookstrs`, whose entries and Done position differ.
pub const SCRAPBOOK_STRINGS: u16 = 144;
/// `GameData/UIText.iff` default dialog button labels (`OK`, `Cancel`, `Yes`, `No`).
pub const DIALOG_BUTTON_STRINGS: u16 = 142;
/// `GameData/UIText.iff` miscellaneous UI strings (`MiscStrings`).
pub const MISC_STRINGS: u16 = 154;

/// `UIGraphics/Res_CPanel.h` `kCamViewAlbum` (`CPanel/Buttons/CamViewAlbum.bmp`).
pub const CAM_VIEW_ALBUM: i32 = 1105;

/// `UIGraphics/Res_CPanel.h` native Scrapbook / Photo Album artwork (`1200..=1206`).
pub const SCRAP_BACK: i32 = 1200;
pub const SCRAP_DONE: i32 = 1201;
pub const SCRAP_DELETE: i32 = 1202;
pub const SCRAP_LEFT: i32 = 1203;
pub const SCRAP_RIGHT: i32 = 1204;
pub const SCRAP_HOME: i32 = 1205;
pub const SCRAP_END: i32 = 1206;

/// Native `scrapback.bmp` dimensions (`700×560`).
pub const NATIVE_WIDTH: i32 = 700;
pub const NATIVE_HEIGHT: i32 = 560;

/// All 7 native Scrapbook / Photo Album `UIGraphics` resource IDs (`1200..=1206`).
pub const SCRAP_RESOURCES: [i32; 7] = [
    SCRAP_BACK,
    SCRAP_DONE,
    SCRAP_DELETE,
    SCRAP_LEFT,
    SCRAP_RIGHT,
    SCRAP_HOME,
    SCRAP_END,
];

/// Required `UIGraphics` fallback resource IDs used by [`PhotoAlbumDialog`].
pub const RESOURCES: [i32; 3] = [BACKGROUND, BUTTON, POPUP_TILER];

/// Maximum character length of a photo title.
pub const MAX_TITLE_LEN: usize = 80;
/// Maximum character length of a photo storybook caption (`Sims.exe` 1.91
/// `cWinScrapbook` `0x52a9b1`: `cTSWinTextEdit2::SetMaxLength(0x1000)`).
pub const MAX_CAPTION_LEN: usize = 4096;

/// Native 1.91 UI text colors (`0x6f2a94..0x6f2aa4`).
const TEXT_NORMAL: [u8; 3] = [195, 205, 205];
const TEXT_HOVER: [u8; 3] = [255, 255, 255];
const TEXT_SELECTED: [u8; 3] = [0, 255, 255];
const TEXT_DISABLED: [u8; 3] = [0x40, 0x5d, 0x5f];
const TEXT_MUTED: [u8; 3] = [132, 152, 186];
const TEXT_WARNING: [u8; 3] = [255, 214, 102];

/// `cTSWinTextEdit2` background fill (`RGB(0, 0, 0x52)` quantized to RGB565).
const ENTRY_FILL: [u8; 3] = rgb565(0x000a);
const ENTRY_BORDER: [u8; 3] = [88, 120, 204];
const ENTRY_FOCUS_BORDER: [u8; 3] = [0, 255, 255];
const DIALOG_FALLBACK_BG: [u8; 3] = [24, 34, 112];
const DIALOG_FALLBACK_BORDER: [u8; 3] = [96, 132, 224];
const PHOTO_MATTE_BG: [u8; 3] = [8, 12, 34];
const PHOTO_MATTE_BORDER: [u8; 3] = [110, 144, 224];
const CONFIRM_BG: [u8; 3] = [56, 24, 36];
const CONFIRM_BORDER: [u8; 3] = [228, 128, 128];

/// Loads the native 1.91 Scrapbook bitmaps (`1200..=1206`), 9-slice frames,
/// button strip, album icon, and bitmap fonts used by [`PhotoAlbumDialog`].
pub fn load_art(ui: &UiGraphics, language: u8) -> Result<Art> {
    Art::load_with_optional(ui, language, &RESOURCES, &SCRAP_RESOURCES)
}

/// Opaque REDB-ready identifier for a household photo album entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PhotoId(pub u64);

/// Read-only view-model of a single photo / storybook page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AlbumEntry {
    pub id: PhotoId,
    pub title: String,
    pub caption: String,
    /// Full-size photo bitmap (drawn aspect-preserving inside the viewport).
    pub image: Option<Image>,
    /// Optional in-game day number when the photo was taken.
    pub sim_day: Option<u32>,
}

/// Read-only household album state passed into [`PhotoAlbumDialog`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AlbumSnapshot {
    pub family_name: String,
    pub entries: Vec<AlbumEntry>,
}

/// Actions emitted by [`PhotoAlbumDialog`] for the host (`sims-game` / REDB).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlbumCommand {
    /// Close the Photo Album modal.
    Close,
    /// User selected a different photo entry.
    SelectEntry(PhotoId),
    /// User confirmed deletion of an album entry.
    DeleteEntry(PhotoId),
    /// User reordered an album entry to `new_index` (`0..entries.len()`).
    MoveEntry { id: PhotoId, new_index: usize },
    /// User committed edited title and caption text for `id`.
    UpdateEntryText {
        id: PhotoId,
        title: String,
        caption: String,
    },
}

/// Keyboard input events accepted by [`PhotoAlbumDialog::handle_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumKey {
    Char(char),
    Backspace,
    Delete,
    Enter,
    Tab,
    Escape,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// Save shortcut (`Ctrl+S`).
    SaveShortcut,
}

/// Which text input field currently has keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditFocus {
    Title,
    Caption,
}

/// Interactive controls inside [`PhotoAlbumDialog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ControlId {
    First,
    Prev,
    Next,
    Last,
    MoveEarlier(PhotoId),
    MoveLater(PhotoId),
    Delete(PhotoId),
    ConfirmDeleteYes(PhotoId),
    ConfirmDeleteNo,
    Save(PhotoId),
    Done,
    TitleBox,
    CaptionBox,
}

/// Computed layout rectangles for a given viewport size.
#[derive(Debug, Clone)]
pub struct AlbumLayout {
    pub modal: Rect,
    /// Whether this layout uses the native `700×560` `scrapback.bmp` (`1200..=1206`) coordinates.
    pub native_scrap: bool,
    pub header_title: [i32; 2],
    pub page_counter: [i32; 2],
    pub photo_viewport: Rect,
    pub title_label_pos: [i32; 2],
    pub title_box: Rect,
    pub caption_label_pos: [i32; 2],
    pub caption_box: Rect,
    pub btn_move_earlier: Rect,
    pub btn_move_later: Rect,
    pub btn_delete: Rect,
    pub btn_save: Rect,
    pub btn_done: Rect,
    pub confirm_bar: Rect,
    pub btn_confirm_yes: Rect,
    pub btn_confirm_no: Rect,
    pub btn_first: Rect,
    pub btn_prev: Rect,
    pub btn_next: Rect,
    pub btn_last: Rect,
}

/// Interactive Photo Album / Family Storybook modal controller.
#[derive(Debug, Clone)]
pub struct PhotoAlbumDialog {
    open: bool,
    strings: AlbumStrings,
    selected_id: Option<PhotoId>,
    /// Draft text synchronized to `selected_id`.
    draft_title: String,
    draft_caption: String,
    title_cursor: usize,
    caption_cursor: usize,
    caption_scroll_line: usize,
    dirty: bool,
    focus: Option<EditFocus>,
    /// Entry awaiting inline delete confirmation, if any.
    pending_delete: Option<PhotoId>,
    /// Pointer state for hover tooltips and press-bound clicks.
    pointer: Option<[i32; 2]>,
    hovered: Option<ControlId>,
    pressed: Option<ControlId>,
    /// Blink timer in microseconds (`CARET_BLINK_US` = 500 ms).
    blink_us: u64,
}

impl Default for PhotoAlbumDialog {
    fn default() -> Self {
        Self::new(AlbumStrings::default())
    }
}

/// One wrapped visual line as a byte range into the source string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WrappedLine {
    start: usize,
    end: usize,
}
