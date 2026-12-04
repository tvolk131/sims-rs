//! Travel shop, wardrobe, pet adoption, and Magic Town vendor modal picker,
//! styled with Complete Collection 1.91's native 9-slice chrome (`3008`, `17`,
//! `5107`).
//!
//! Covers all Complete Collection destination & vendor pickers:
//! - Downtown boutiques (formal, swimwear, pajamas, winterwear, everyday)
//! - Vacation Island souvenir and rental kiosks
//! - Unleashed pet adoption displays
//! - Studio Town wardrobe racks
//! - Magic Town spell, ingredient, and MagiCoin vendors
//!
//! Localized labels are loaded at runtime from `GameData/UIText.iff` (`STR#`
//! 142, 220, 221) via [`ShopStrings::load`]; no verbatim game prose is embedded
//! in source or tests.

mod draw;
mod input;
mod layout;
mod model;
mod paint;
mod state;
mod strings;

pub use model::{
    ChoiceDialog, ChoiceMetrics, CurrencyKind, ShopCommand, ShopHit, ShopItem, ShopKind,
    ShopLayout, ShopSnapshot, Wallet, WardrobeCategory,
};
pub use strings::ShopStrings;

use crate::Result;
use crate::art::Art;
use crate::dialog::{BACKGROUND, BUTTON};
use crate::font::Font;
use crate::neighborhood::art_id::POPUP_TILER;
use sims_content::ui_graphics::UiGraphics;
use std::sync::OnceLock;

/// `kClothingDialogPrevious` (`Res_CPanel.h`,
/// `Nbhd/DesignCharSkinsLeftBtn.bmp`, four 18×34 cells).
pub const CLOTHING_PREVIOUS: i32 = 300;
/// `kClothingDialogNext` (`Nbhd/DesignCharSkinsRightBtn.bmp`).
pub const CLOTHING_NEXT: i32 = 301;

/// `UIGraphics` resource IDs used by [`ShopPickerDialog`]:
/// `PopupInfoTiles.bmp` (`3008`), `WinBtn.bmp` (`17`),
/// `HotspotPopupTiler.TGA` (`5107`), and the choice dialogs' arrows.
pub const RESOURCES: [i32; 5] = [
    BACKGROUND,
    BUTTON,
    POPUP_TILER,
    CLOTHING_PREVIOUS,
    CLOTHING_NEXT,
];

/// The 3D view of the clothing and charm choice dialogs (`0x509779`: 200
/// by 300). The pet dialog's view fills its window between the arrows
/// instead (see [`ShopPickerDialog::layout`]), so its picture is drawn at
/// the layout's [`ShopLayout::preview_pane`] size.
pub const CHOICE_VIEW: [u32; 2] = [200, 300];

/// `GameData/UIText.iff` default dialog button labels (`STR# 142`).
pub const DIALOG_LABELS_STR: u16 = 142;
/// `GameData/UIText.iff` clothing / wardrobe picker labels (`STR# 220`).
pub const CLOTHING_STR: u16 = 220;
/// `GameData/UIText.iff` pet adoption picker labels (`STR# 221`).
pub const PET_STR: u16 = 221;
/// `GameData/UIText.iff` Charm Transform labels (`STR# 273`, loaded by
/// `cWinCharmDlg` at `0x536c26`).
pub const CHARM_STR: u16 = 273;

/// The font the choice dialogs' titles are measured and drawn in
/// (`[0x6f2b04]`, slot 16 of the table at `0x6f2ac4`: `0x50921f`, the
/// charm's `0x536d1e`, the pet's `0x521a35`).
pub const TITLE_FONT: u8 = 16;

/// The font a standard button's label is measured in (`[0x6f2af4]`, slot
/// 12: `0x5f745c`).
const BUTTON_FONT: u8 = 12;

/// Loads the native 1.91 9-slice frames, button strip, and bitmap fonts used
/// by [`ShopPickerDialog`], with the choice dialogs' title font
/// ([`TITLE_FONT`]) when the install has it.
pub fn load_art(ui: &UiGraphics, language: u8) -> Result<Art> {
    let mut art = Art::load(ui, language, &RESOURCES)?;
    if let Ok(bytes) = ui.read("Fonts/variablesans_16.ffn")
        && let Ok(parsed) = sims_formats::ffn::Font::parse(&bytes)
    {
        art.insert_font(TITLE_FONT, Font::new(parsed));
    }
    Ok(art)
}

/// Standard 1.91 UI text colors (`0x6f2a94..0x6f2aa4`).
const TEXT_NORMAL: [u8; 3] = [195, 205, 205];
const TEXT_HOVER: [u8; 3] = [255, 255, 255];
const TEXT_SELECTED: [u8; 3] = [0, 255, 255];
const TEXT_DISABLED: [u8; 3] = [0x40, 0x5d, 0x5f];
const TEXT_WARNING: [u8; 3] = [255, 214, 102];
const TEXT_ERROR: [u8; 3] = [255, 118, 118];
const TEXT_OK: [u8; 3] = [120, 238, 160];
const TEXT_MAGIC: [u8; 3] = [208, 152, 255];

const DIALOG_FALLBACK_BG: [u8; 3] = [24, 34, 112];
const DIALOG_FALLBACK_BORDER: [u8; 3] = [96, 132, 224];
const LIST_BG: [u8; 3] = [12, 20, 74];
const LIST_BORDER: [u8; 3] = [66, 96, 176];
const CARD_BG: [u8; 3] = [18, 28, 92];
const CARD_HOVER_BG: [u8; 3] = [26, 44, 122];
const CARD_SELECTED_BG: [u8; 3] = [24, 72, 148];
const ICON_SLOT_BG: [u8; 3] = [10, 16, 56];
const DETAIL_BG: [u8; 3] = [14, 22, 82];

/// Card row height in pixels inside the scrollable item list.
const CARD_HEIGHT: i32 = 54;
/// Width of the vertical scroll button column when items overflow.
const SCROLL_BTN_WIDTH: i32 = 22;

/// Interactive Travel Shop, Wardrobe, Pet Adoption & Magic Vendor picker.
#[derive(Debug, Clone, Default)]
pub struct ShopPickerDialog {
    open: bool,
    selected_item_id: Option<String>,
    scroll_offset: usize,
    follow_selection: bool,
    hovered: Option<ShopHit>,
    /// Where the pointer was last seen over the open dialog, kept so the
    /// item card under it is measured again when the list moves under a
    /// still pointer (a scroll, or a selection the list follows): the
    /// card hover is the card at this point, never the card that was
    /// there before the list moved.
    pointer: Option<[i32; 2]>,
    pressed: Option<ShopHit>,
    pressed_item: Option<(String, CurrencyKind, i32)>,
    /// A choice dialog's measures, taken by
    /// [`ShopPickerDialog::measure_choice`] or at its first draw after
    /// [`ShopPickerDialog::open`] (native measures once, when it makes the
    /// dialog); until then, and for another choice, the layout takes
    /// [`ChoiceMetrics::default`].
    choice_metrics: OnceLock<(ChoiceDialog, ChoiceMetrics)>,
    /// The measures a choice dialog's press was hit with. Until the
    /// release, the dialog is laid out, drawn and hit with them, even when
    /// the first draw measured it in between, so what shows under the
    /// pointer is what the release hits. Native lays the dialog out when
    /// it makes it (0x521b2a..0x521d0c), before any input reaches it.
    pressed_metrics: Option<ChoiceMetrics>,
}
