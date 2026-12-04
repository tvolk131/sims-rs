//! Message dialogs: what the Dialog primitive asks the player, drawn the
//! way the original draws it.
//!
//! The simulation keeps only a dialog's record: its caller, the
//! instruction's operands and its status (`sims_sim::Dialog`). What the
//! dialog says is presentation, so it is read here: the strings are
//! entries of the caller's code owner's `STR#` 301, picked by the
//! operands, and the icon is one of its `BMP_` chunks.
//!
//! The layout is the original's (0x523fe3, 0x524257, 0x535266), read
//! from the exe and checked against a screenshot of the original at 800
//! by 600 (the Magic Town notice on the Goth house);
//! `docs/decisions/20261115-message-dialog-layout.md` says what is read
//! and what is inferred.

use crate::art::{Art, KEY};
use crate::command::Command;
use crate::font::Font;
use crate::frame::{Frame, Rect};
use crate::household::{Acquaintances, Careers, Faces, Fame, loaded_us_english};
use crate::hud::{LABEL, rgb565};
use crate::thumbnail::Thumbnails;
use crate::{Error, Result};
use sims_content::ui_graphics::{US_ENGLISH, UiGraphics};
use sims_content::{Catalog, CatalogText, Index, Install};
use sims_formats::bitmap::{self, Image};
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;
use sims_sim::{Dialog, World};
use std::cell::Cell;

mod draw;
mod icons;
mod layout;
mod load;
mod message;
mod state;
#[cfg(test)]
mod tests;
mod tokens;

pub use draw::{
    DialogFadeState, choice_at, draw, draw_nine_slice, draw_nine_slice_alpha, draw_with_state,
    draw_with_state_alpha, press, press_with_state,
};
pub(crate) use draw::{draw_button, draw_multiline_entry, multiline_caret_metrics};
use draw::{entry_slide, multiline_caret_line, multiline_scroll_y, wrap_multiline_ranges};
pub use icons::{NamedIcon, job_row, named_icon};
use icons::{
    catalog_description, catalog_display_name, is_listed_person, master_guid_opt,
    resolve_guid_icon, resolve_named_icon,
};
pub(crate) use layout::BUTTON_SIZE;
use layout::{ASPECT, BODY_FONT, INSET, LARGE_ASPECT, TITLE_FONT};
pub use layout::{Layout, anchored_origin, dismiss_rect, layout, layout_with_anchor};
use message::{BUTTON_DISABLED, ENTRY_FILL, ENTRY_HEIGHT, MISSING};
pub(crate) use message::{BUTTON_HOVER, BUTTON_SELECTED};
pub use message::{
    CARET_BLINK_US, DialogContext, ENTRY_MOST, ENTRY_START, FamilyInfo, FrameStyle, Labels,
    Message, Presentation, SAVE_CARD_DESC_MOST, SAVE_CARD_NAME_MOST, erase, pending, type_into,
};
pub use state::{DialogState, clipboard_text, single_line_text};
use state::{SAVE_CARD_DESC_FILL, SAVE_CARD_DESC_FONT, SAVE_CARD_DESC_INK, char_byte_index};
use tokens::format_dialog_text;
pub(crate) use tokens::format_hour;
pub use tokens::format_text;

/// The string table a private dialog's text comes from.
pub const STRINGS: u16 = 301;
/// The table of default button labels in `GameData/UIText.iff`: 1 OK,
/// 2 Cancel, 3 Yes, 4 No.
pub const LABELS: u16 = 142;
/// The table of localized keyboard hotkeys in `GameData/UIText.iff`
/// (`0x4f370d..0x4f374e`: 7 Yes, 8 No -> stored in `[0x6d7530]`).
pub const HOTKEYS: u16 = 161;
/// A dialog's icon is `BMP_` 5000 plus operand 1 in the caller's file
/// (icon mode 3; legacy-final:crates/sims-vm/src/dialog.rs `private_bitmap_id`).
pub const ICONS: u16 = 5000;
/// The shared `WinBtn.bmp` (registered at 0x4efe20, 0x4efe33 and
/// 0x5e7d90): four cells of 65 by 33 (normal, selected, hover, disabled).
pub const BUTTON: i32 = 17;
/// The dialog frame 9-slice tile sheet (`kCatalogPopupBackTiles`,
/// `PopupInfoTiles.bmp`, 36×36 = 3×3 grid of 12×12 tiles, registered at
/// CtrlMgr slot 5 at `0x4efe3b..0x4efe59` and loaded in `cTSWinMsgBox::Init`
/// at `0x523528..0x523536`).
pub const BACKGROUND: i32 = 3008;
/// The generic dialog frame 9-slice tile sheet (`kSMSystemGenDlgEdge`,
/// `GenDlg.bmp`, 30×30 = 3×3 grid of 10×10 tiles, CtrlMgr slot 9 at
/// `0x4efec9..0x4efede`, used by `cTSWinGenDlg::Init` at `0x5e8f3d`).
pub const GENERIC_FRAME: i32 = 22;
/// The portrait backing bitmap (`kPictureDialogStub`, `SimStub.BMP`,
/// 133×103, loaded at `0x523572`) drawn behind 45×45 (`0x2d × 0x2d`)
/// dialog icons (`0x524660..0x524782`, `0x524a6c..0x524ae7`).
pub const ICON_STUB: i32 = 4992;
/// The dismiss box a non-modal dialog shows in place of its buttons
/// (`MinimizeBox.bmp`, 48×11: four 12×11 cells, normal, selected, hover,
/// disabled, as [`BUTTON`]'s; legacy-final:crates/sims-app/src/tutorial_dialog.rs).
pub const DISMISS: i32 = 31;
/// The dismiss box's size and how far in from the dialog's top right
/// corner it sits (the old prototype's `Card::layout`).
pub const DISMISS_SIZE: [i32; 2] = [12, 11];
const DISMISS_MARGIN: i32 = 5;
/// A radio dialog's unchecked row (`kNewOptionRadio`, `NewRadio.bmp`,
/// 80×20: four 20×20 cells, normal, selected, hover, disabled, as
/// [`BUTTON`]'s), which every row starts with (`cWinRadioDialogBox`,
/// `0x527257..0x527305`).
pub const RADIO: i32 = 4820;
/// The checked row's art (`kNewOptionRadioSelected`, `NewRadioSelected.bmp`,
/// 80×20), swapped in for the first row at `0x527400` and for a clicked
/// row at `0x527874`.
pub const RADIO_SELECTED: i32 = 4821;
/// The art a dialog needs besides the fonts. The portrait template
/// (4600) makes a person's icon, the first cell of their portrait atlas
/// (`0x4363d1..0x4363e8`, `0x4e7082`).
pub const RESOURCES: [i32; 8] = [
    BUTTON,
    BACKGROUND,
    GENERIC_FRAME,
    ICON_STUB,
    DISMISS,
    RADIO,
    RADIO_SELECTED,
    crate::household::TEMPLATE,
];
/// The tutorial controller's GUID: the original compares a dialog's
/// caller with it and shows that caller's dialogs without a title (the
/// old prototype's `Presentation::capture`; the same controller
/// `sims_sim::load` names).
pub const TUTORIAL_CONTROLLER: u32 = 0xC324_9A1D;
