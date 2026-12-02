//! The control panel's Options mode (`cWinOptions`, vtable `0x66c428`,
//! `0x513dc4..0x5179e5`): the action buttons (Save, Neighborhood, Quit),
//! the three subpanel tabs (Graphics, Sound, Play), and their checkboxes,
//! 3-way detail radio groups, and 11-step volume sliders.
//!
//! Coordinates and labels come from `GameData/UIText.iff STR# 145`
//! (`0x5140d4..0x5140e0`, parsed by `0x5001cc` as `"(x;y)"`). Confirmation
//! dialog strings for Save, Quit, and Reset Tutorial come from `STR# 153`.

use crate::art::Art;
use crate::command::{
    Command, DetailLevel, OptionsAction, OptionsHelp, OptionsRadio, OptionsTab, OptionsToggle,
    VolumeChannel,
};
use crate::dialog;
use crate::frame::{Frame, Rect};
use crate::hud::{Align, Item, Kind, LABEL, rgb565};
use crate::{Error, Result};
use sims_content::Install;
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;

mod layout;
mod state;
#[cfg(test)]
mod tests;
mod texts;
mod widgets;

use layout::LABEL_FONT;
pub use layout::{layout_strip, layout_strip_for_lot, layout_strip_with};
pub use state::{
    GraphicsOptions, LotVisibility, OPTN_CHUNK_ID, OptionsState, PlayOptions, SoundOptions,
    VOLUME_MAX,
};
pub use texts::{CONFIRM_STRINGS, OPTIONS_STRINGS, OptionsTexts, parse_pair};
pub use widgets::{
    OptionsBalloon, SLIDER_CELL_WIDTH, SLIDER_HEIGHT, draw_balloon, draw_balloon_with_alpha,
    draw_slider, draw_toggle, draw_tooltip, layout_balloon, slider_thumb_x, slider_value_at,
    tooltip_rect,
};

/// Resources the options panel draws (`UIGraphics/Res_CPanel.h`, loaded in
/// `cWinOptions::Init` at `0x513ef0..0x513f5a`, `0x514145`, `0x514280`, and
/// `0x5159a2`).
pub mod id {
    /// Horizontal divider (`OptionsToothpkHoriz.bmp`, 201×2, `0x513f43`).
    pub const TOOTHPICK_HORIZ: i32 = 4916;
    /// Vertical divider (`OptionsToothpkVert.bmp`, 2×89, `0x513f55`).
    pub const TOOTHPICK_VERT: i32 = 4917;
    /// Save action button (`OptSave.BMP`, 156×39, 4 cells of 39×39, `0x66c368`).
    pub const SAVE: i32 = 4950;
    /// Neighborhood action button (`OptNbhd.bmp`, 196×37, 4 cells of 49×37, `0x66c364`).
    pub const NEIGHBORHOOD: i32 = 4951;
    /// Quit action button (`OptExit.bmp`, 200×40, 4 cells of 50×40, `0x66c36c`).
    pub const QUIT: i32 = 4952;
    /// 6-cell checkbox strip (`optcheckbox.bmp`, 120×21, 6 cells of 20×21, `0x513f0d`, `0x5e4dbb`).
    pub const CHECKBOX: i32 = 4953;
    /// 6-cell radio strip (`optradio.bmp`, 120×20, 6 cells of 20×20, `0x513efb`, `0x5376cd`).
    pub const RADIO: i32 = 4954;
    /// Active volume slider strip (`optslideron.bmp`, 44×14, 4 cells of 11×14, `0x513f1f`).
    pub const SLIDER_ON: i32 = 4955;
    /// Muted (step 0) volume slider strip (`optslideroff.bmp`, 44×14, 4 cells of 11×14, `0x513f31`).
    pub const SLIDER_OFF: i32 = 4956;
    /// Graphics Options tab (`optgraphics.bmp`, 152×40, 4 cells of 38×40, `0x66c370`).
    pub const GRAPHICS: i32 = 4957;
    /// Sound Options tab (`optsound.bmp`, 188×40, 4 cells of 47×40, `0x66c374`).
    pub const SOUND: i32 = 4958;
    /// Play Options tab (`optplay.bmp`, 220×40, 4 cells of 55×40, `0x66c378`).
    pub const PLAY: i32 = 4959;
    /// Reset Tutorial button (`opttutreset.BMP`, 88×30, 4 cells of 22×30, `0x51599d`).
    pub const TUTORIAL_RESET: i32 = 4960;
    /// Save-house confirmation card bitmap (`0x1382`, `0x50d8b4`).
    pub const SAVE_CARD: i32 = 4994;
}

/// Every resource the options panel needs, for [`Art::load`].
pub const RESOURCES: [i32; 13] = [
    id::TOOTHPICK_HORIZ,
    id::TOOTHPICK_VERT,
    id::SAVE,
    id::NEIGHBORHOOD,
    id::QUIT,
    id::CHECKBOX,
    id::RADIO,
    id::SLIDER_ON,
    id::SLIDER_OFF,
    id::GRAPHICS,
    id::SOUND,
    id::PLAY,
    id::TUTORIAL_RESET,
];

/// Optional `kPopupOpt*` help-balloon illustrations (`0x66c394..0x66c410`,
/// UIGraphics IDs `3700..=3717`), loaded via [`Art::load_optional`].
pub const HELP_RESOURCES: [i32; 18] = [
    3700, 3701, 3702, 3703, 3704, 3705, 3706, 3707, 3708, 3709, 3710, 3711, 3712, 3713, 3714, 3715,
    3716, 3717,
];

/// Maps an [`OptionsHelp`] setting to its `kPopupOpt*` UIGraphics bitmap ID
/// from the native table at `0x66c394..0x66c410`.
pub const fn help_bitmap(help: OptionsHelp) -> i32 {
    match help {
        OptionsHelp::AntiAlias => 3700,
        OptionsHelp::Shadows => 3711,
        OptionsHelp::Lighting => 3706,
        OptionsHelp::InterfaceEffects => 3714,
        OptionsHelp::TerrainDetail => 3713,
        OptionsHelp::CharacterDetail => 3703,
        OptionsHelp::Fx => 3710,
        OptionsHelp::Music => 3708,
        OptionsHelp::Vox => 3715,
        OptionsHelp::AutoCentering => 3701,
        OptionsHelp::FreeWill => 3705,
        OptionsHelp::EdgeScrolling => 3704,
        OptionsHelp::SimInBackground => 3712,
        OptionsHelp::ResetTutorial => 3717,
        OptionsHelp::QuickTips => 3709,
        OptionsHelp::AutoSnapshot => 3702,
        OptionsHelp::LivePip => 3707,
        OptionsHelp::ExportHtml => 3716,
    }
}
