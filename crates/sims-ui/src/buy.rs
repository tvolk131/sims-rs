//! Buy Mode catalog indexing, layout, drawing, and hit-testing
//! (`cWinCatalog` at `0x5050e4`..`0x507fff`, `Catalog` at `0x4cd149`,
//! `0x4cd9a5`, and `cWinCatalogPopup` at `0x508342`).

use crate::art::Art;
use crate::command::Command;
use crate::dialog;
use crate::frame::{Frame, Rect};
use crate::hud::STRIP;
use crate::thumbnail::{SIZE as CELL, TEMPLATE, Thumbnails};
use sims_content::ui_graphics::US_ENGLISH;
use sims_content::{BuyEligibility, BuyLabels, CatalogText};
use sims_content::{Catalog, Index, Install};
use sims_formats::behavior::InteractionTable;
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;
use std::collections::BTreeMap;

mod availability;
mod catalog;
mod dispose;
mod drawing;
mod labels;
mod panel_layout;
mod state;
#[cfg(test)]
mod tests;

pub use availability::BuyAvailability;
use availability::SortWords;
pub use catalog::BuyCatalog;
pub use dispose::{
    DISPOSE_POPUP_X, DISPOSE_SLIDE_DURATION_US, DISPOSE_TEXT_X, DISPOSE_TEXT_Y, DISPOSE_THUMB_RECT,
    DisposeSlideState, SellInfo, draw_dispose_popup, layout_dispose_popup,
};
pub use drawing::{draw, draw_with_slide};
pub use labels::{RatingLabels, SellLabels, card_header};
pub use panel_layout::{
    BuyLayout, BuyWidget, BuyWidgetKind, PopupCard, SellPrompt, layout, layout_with_sell,
};

/// Which lot catalog mode Buy Mode filters against (`0x4cb8e7..0x4cbaa8`,
/// `0x507288`). Residential lots use By-Function / By-Room (`+0x4e`/`+0x50`),
/// while each expansion's commercial lots use its own 5-category sort word
/// (`+0xbe`, `+0xc2`, `+0xc6`, `+0xce`, `+0xd0`) plus function subcategories.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum BuyZone {
    #[default]
    Residential,
    Downtown,
    Vacation,
    Community,
    StudioTown,
    MagicTown,
}

impl BuyZone {
    /// Selects the authentic Complete Collection Buy Mode catalog zone for a
    /// lot ID (`globals[10]`) and neighborhood zoning (`1` residential, `2`
    /// community).
    ///
    /// Only zoning `2` selects the community catalog: a lot missing from the
    /// zoning table reads `0` (`0x42b9e3`), so `0x40747c` is false and Buy
    /// Mode entry falls through to the residential catalog (`0x4cebf4`),
    /// whatever the lot's number.
    pub const fn for_lot(lot_id: i16, zoning: Option<i32>) -> Self {
        match lot_id {
            21..=30 => Self::Downtown,
            40..=49 => Self::Vacation,
            81..=89 => Self::StudioTown,
            93..=98 => Self::MagicTown,
            _ if matches!(zoning, Some(2)) => Self::Community,
            _ => Self::Residential,
        }
    }

    /// The catalog 0x506765 switches on for this zone and `sort`, the row
    /// of `UIText.iff` STR# 150 its category buttons read
    /// ([`BuyLabels::label`]): 0 by room and 1 by function on a residential
    /// lot, then 2 Downtown, 3 Vacation, 4 Community, 5 Studio Town and 6
    /// Magic Town (checked against the strings of each row).
    pub const fn catalog(self, sort: BuySort) -> usize {
        match self {
            Self::Residential => match sort {
                BuySort::ByRoom => 0,
                BuySort::ByFunction => 1,
            },
            Self::Downtown => 2,
            Self::Vacation => 3,
            Self::Community => 4,
            Self::StudioTown => 5,
            Self::MagicTown => 6,
        }
    }

    /// The STR# 150 column of each top-level category button, in button
    /// order: the columns [`BuyLabels::shown`] leaves at the root (0 to 7
    /// residential; 0 to 3 and 7 on a commercial lot, which hides 4 to 6).
    /// The commercial columns are [`COMMERCIAL_BITS`]' bits.
    pub fn root_columns(self) -> Vec<usize> {
        let catalog = self.catalog(BuySort::ByFunction);
        (0..8)
            .filter(|&column| BuyLabels::shown(catalog, 0, column))
            .collect()
    }

    /// Number of top-level category buttons for this zone (`8` on Residential,
    /// `5` on all five expansion commercial lot types).
    pub const fn category_count(self) -> usize {
        match self {
            Self::Residential => 8,
            Self::Downtown
            | Self::Vacation
            | Self::Community
            | Self::StudioTown
            | Self::MagicTown => 5,
        }
    }
}

/// Buy Mode catalog sort order (`[ui + 0xa0]`, `0x4cea5d`, `0x507288`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum BuySort {
    /// Sort by room (Living, Dining, Bedroom, Study, Kitchen, Bath, Outside, Misc).
    ByRoom,
    /// Sort by function (Seating, Surfaces, Decorative, Electronics,
    /// Appliances, Plumbing, Lighting, Miscellaneous) — the default on a
    /// residential lot (`0x4cebf4`).
    #[default]
    ByFunction,
}

/// The Buy Mode controller's remembered catalog page per category and
/// subcategory: 64 dwords at `[ui + 0xec]`, indexed `category * 8 +
/// subcategory` and shared by every sort and zone. The controller zeroes it
/// when it is built (`0x4ce1e5..0x4ce25c`) and on F2 or a Buy button press
/// in Buy Mode (`0x4cfe1c`, called from `0x4d17db` and `0x53a4eb`); entering
/// Buy Mode keeps it (`0x4cebfc` only clears the inside-a-category flag).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuyPageMemory([usize; 64]);

impl Default for BuyPageMemory {
    fn default() -> Self {
        Self([0; 64])
    }
}

impl BuyPageMemory {
    const fn slot(category: usize, subcategory: usize) -> Option<usize> {
        let index = category * 8 + subcategory;
        if subcategory < 8 && index < 64 {
            Some(index)
        } else {
            None
        }
    }

    /// The page remembered for `category`/`subcategory` (`0x4cf47a`).
    pub fn get(&self, category: usize, subcategory: usize) -> usize {
        Self::slot(category, subcategory).map_or(0, |i| self.0[i])
    }

    /// Remembers `page` for `category`/`subcategory` (`0x4cf4eb`,
    /// `0x4cf8c5`).
    pub fn set(&mut self, category: usize, subcategory: usize, page: usize) {
        if let Some(i) = Self::slot(category, subcategory) {
            self.0[i] = page;
        }
    }
}

/// Interactive state of the Buy Mode catalog strip.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BuyState {
    pub zone: BuyZone,
    pub sort: BuySort,
    /// Selected top-level category (`0..8` on Residential, `0..5` on commercial
    /// expansion lots), or `None` when top-level category icons are shown
    /// (`[ui + 0xa4] == 0`).
    pub category: Option<usize>,
    /// Selected subcategory `0..8` within `category`.
    pub subcategory: usize,
    /// Zero-based page index within the filtered catalog grid.
    pub page: usize,
    /// Currently selected catalog master GUID, if any.
    pub selected: Option<u32>,
    /// Remembered page per category and subcategory (`[ui + 0xec]`).
    pub pages: BuyPageMemory,
}

/// Interaction-table user restriction shown in Buy Mode hover popups from
/// `GameData/UIText.iff STR# 160[14, 15, 17, 18, 19]` (`0x45775c..0x457978`,
/// `0x5086c5..0x50873e`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UsageRestriction {
    /// `STR# 160[14]`: `"Can only be used by adults"`.
    AdultsOnly,
    /// `STR# 160[15]`: `"Can only be used by kids"`.
    KidsOnly,
    /// `STR# 160[17]`: `"Can only be used by pets"`.
    PetsOnly,
    /// `STR# 160[18]`: `"Can only be used by dogs"`.
    DogsOnly,
    /// `STR# 160[19]`: `"Can only be used by cats"`.
    CatsOnly,
}

impl UsageRestriction {
    /// Zero-based index into `GameData/UIText.iff STR# 160`.
    pub const fn str160_index(self) -> usize {
        match self {
            Self::AdultsOnly => 14,
            Self::KidsOnly => 15,
            Self::PetsOnly => 17,
            Self::DogsOnly => 18,
            Self::CatsOnly => 19,
        }
    }
}

/// One Buy Mode catalog entry (`0x4cd149`, `0x4cbd44`, `0x4cb9cd..0x4cbaa8`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuyItem {
    pub guid: u32,
    pub price: i32,
    pub name: String,
    pub description: String,
    /// OBJD `+0x4e` (word 39): residential room sort bitmask (`0x4cb8e7`, `0x4cb905`).
    pub room_sort: u16,
    /// OBJD `+0x50` (word 40): function sort bitmask (`0x4cb91d`).
    pub function_sort: u16,
    /// OBJD `+0xbc` (word 94): function subsort bitmask (`0x4cb93b`).
    pub function_subsort: u16,
    /// OBJD `+0xbe` (word 95): Hot Date Downtown sort bitmask (`0x4cb9cd`).
    pub downtown_sort: u16,
    /// OBJD `+0xc2` (word 97): Vacation Island sort bitmask (`0x4cb9ee`).
    pub vacation_sort: u16,
    /// OBJD `+0xc6` (word 99): Unleashed Old Town / Community sort bitmask (`0x4cba0f`).
    pub community_sort: u16,
    /// OBJD `+0xce` (word 103): Superstar Studio Town sort bitmask (`0x4cba30`).
    pub studio_sort: u16,
    /// OBJD `+0xd0` (word 104): Makin' Magic Magic Town sort bitmask (`0x4cba51`).
    pub magic_sort: u16,
    /// OBJD `+0x8a` (word 69): nonzero for Build-mode catalog objects.
    pub build_mode_type: i16,
    /// OBJD `+0xa4..+0xb0` (words 82..88): Hunger, Comfort, Hygiene, Bladder,
    /// Energy, Fun, Room motive ratings (`0x457a36` cases `0..7`).
    pub ratings: [i16; 7],
    /// OBJD `+0xb2` full 16-bit skill/activity rating flags (`0x457a36` cases
    /// `7..14`: Cooking, Mechanical, Logic, Body, Creativity, Charisma, Study,
    /// plus upper bits preserved without truncation).
    pub skill_flags: u16,
    /// TTAB user restriction (`0x45775c..0x457978`: adults/kids/pets/dogs/cats).
    pub usage_restriction: Option<UsageRestriction>,
    /// TTAB group-activity flag (`0x4579da`: `"Group Activity"`, `STR# 160[16]`).
    pub group_activity: bool,
}

impl BuyItem {
    /// Returns the catalog sort bitmask for `zone`.
    pub const fn sort_word(&self, zone: BuyZone) -> u16 {
        match zone {
            BuyZone::Residential => self.room_sort | self.function_sort,
            BuyZone::Downtown => self.downtown_sort,
            BuyZone::Vacation => self.vacation_sort,
            BuyZone::Community => self.community_sort,
            BuyZone::StudioTown => self.studio_sort,
            BuyZone::MagicTown => self.magic_sort,
        }
    }
}

/// Function-sort category bitmasks in UI slot order `0..8` (`0x507288`).
pub const FUNCTION_BITS: [u16; 8] = [0x01, 0x02, 0x20, 0x08, 0x04, 0x10, 0x80, 0x40];

/// Function-subsort masks in UI slot order `0..8` (`0x507288`).
/// Slots 4 and 5 are shown only for category 7 (Miscellaneous); slot 6 is `+`
/// (other) and slot 7 is `∞` (all).
pub const FUNCTION_SUB_MASKS: [u16; 8] = [0x01, 0x02, 0x04, 0x08, 0x20, 0x40, 0x90, 0xff];

/// Room-sort category bitmasks in UI slot order `0..8` (`0x507288`).
pub const ROOM_BITS: [u16; 8] = [0x08, 0x20, 0x02, 0x80, 0x01, 0x04, 0x10, 0x40];

/// Expansion commercial category bitmasks in UI slot order `0..5`
/// (`0x6cc464..0x6cc500`, `0x4cb9cd..0x4cba6f`).
pub const COMMERCIAL_BITS: [u16; 5] = [0x01, 0x02, 0x04, 0x08, 0x80];

/// UIGraphics bitmap IDs from `0x6cc3fc..0x6cc684` and `0x5050e4`.
pub const PREV_ARROW: i32 = 102;
pub const NEXT_ARROW: i32 = 101;
pub const FUNC_CAT_BMPS: [i32; 8] = [150, 151, 152, 153, 154, 155, 156, 157];
pub const ROOM_CAT_BMPS: [i32; 8] = [158, 159, 160, 161, 162, 163, 164, 165];
pub const ROOM_SUB_BMPS: [i32; 8] = [210, 211, 212, 213, 214, 215, 216, 217];
pub const BACK_FUNC_BMPS: [i32; 8] = [170, 171, 172, 173, 174, 175, 176, 177];
pub const BACK_ROOM_BMPS: [i32; 8] = [180, 181, 182, 183, 184, 185, 186, 187];
pub const DOWNTOWN_CAT_BMPS: [i32; 5] = [200, 201, 202, 203, 204];
pub const BACK_DOWNTOWN_BMPS: [i32; 5] = [190, 191, 192, 193, 194];
pub const DOWNTOWN_SUB_BMPS: [i32; 8] = [220, 221, 222, 223, 224, 225, 226, 227];
pub const VACATION_CAT_BMPS: [i32; 5] = [230, 231, 232, 233, 234];
pub const BACK_VACATION_BMPS: [i32; 5] = [195, 196, 197, 198, 199];
pub const VACATION_SUB_BMPS: [i32; 8] = [240, 241, 242, 243, 244, 245, 246, 247];
pub const COMMUNITY_CAT_BMPS: [i32; 5] = [250, 251, 252, 253, 254];
pub const BACK_COMMUNITY_BMPS: [i32; 5] = [255, 256, 257, 258, 259];
pub const COMMUNITY_SUB_BMPS: [i32; 8] = [260, 261, 262, 263, 264, 265, 266, 267];
pub const STUDIO_CAT_BMPS: [i32; 5] = [273, 274, 276, 275, 277];
pub const BACK_STUDIO_BMPS: [i32; 5] = [268, 269, 270, 271, 272];
pub const MAGIC_CAT_BMPS: [i32; 5] = [1705, 1706, 1708, 1707, 1709];
pub const BACK_MAGIC_BMPS: [i32; 5] = [1700, 1701, 1702, 1703, 1704];
pub const SUBCAT_MISC_PETS: i32 = 1574;
pub const SUBCAT_MISC_MAGIC: i32 = 1575;
pub const SUBCAT_OTHER: i32 = 1580;
pub const SUBCAT_ALL: i32 = 1581;

/// One catalog's eight button origins: screen x and strip-relative y.
pub type ButtonOrigins = [[i32; 2]; 8];

/// The residential by-function root origins (`0x6f3550`).
const FUNC_CAT_POS: ButtonOrigins = [
    [242, 8],
    [279, 16],
    [322, 1],
    [369, 4],
    [241, 61],
    [285, 59],
    [322, 55],
    [364, 64],
];

/// The residential by-room root origins (`0x6f35d0`).
const ROOM_CAT_POS: ButtonOrigins = [
    [242, 7],
    [281, 3],
    [323, 7],
    [361, 4],
    [239, 53],
    [284, 59],
    [322, 55],
    [364, 64],
];

/// The commercial root origins (`0x6f34d0`, `0x6f3450`, `0x6f3410`,
/// `0x6f33d0`). Columns 4 to 6 are kept although a commercial lot hides
/// them (`0x506944..0x506959`).
const COMMERCIAL_CAT_POS: ButtonOrigins = [
    [242, 8],
    [284, 12],
    [318, 12],
    [369, 14],
    [241, 61],
    [285, 59],
    [322, 55],
    [364, 64],
];

/// The fifth commercial table (`0x6f3490`): column 3 is 11 px left of the
/// other four tables' (`358` against `369`).
const STUDIO_CAT_POS: ButtonOrigins = [
    [242, 8],
    [284, 12],
    [318, 12],
    [358, 14],
    [241, 61],
    [285, 59],
    [322, 55],
    [364, 64],
];

/// Every catalog's subcategory origins: the seven tables `0x6f3590`,
/// `0x6f3510`, `0x6f3390`, `0x6f32d0`, `0x6f3290`, `0x6f3350` and
/// `0x6f3310` hold the same eight points.
const SUBCAT_POS: ButtonOrigins = [
    [251, 10],
    [289, 10],
    [327, 10],
    [365, 10],
    [251, 58],
    [289, 58],
    [327, 58],
    [365, 58],
];

/// The root category origins of each catalog, by [`BuyZone::catalog`]:
/// 0x506765 switches on the catalog and indexes the table by the button's
/// STR# 150 column ([`BuyZone::root_columns`]), so a commercial lot's five
/// buttons sit at columns 0 to 3 and 7.
pub const ROOT_POSITIONS: [ButtonOrigins; 7] = [
    ROOM_CAT_POS,
    FUNC_CAT_POS,
    COMMERCIAL_CAT_POS,
    COMMERCIAL_CAT_POS,
    COMMERCIAL_CAT_POS,
    STUDIO_CAT_POS,
    COMMERCIAL_CAT_POS,
];

/// Where [`ROOT_POSITIONS`]' tables live in the 1.91 image, by catalog
/// (`0x506974..0x506f7b`); they are filled at start-up (`0x504411..0x5048c9`).
pub const ROOT_POSITION_TABLES: [u32; 7] = [
    0x6f35d0, 0x6f3550, 0x6f34d0, 0x6f3450, 0x6f3410, 0x6f3490, 0x6f33d0,
];

/// The subcategory origins of each catalog, by [`BuyZone::catalog`].
pub const SUBCATEGORY_POSITIONS: [ButtonOrigins; 7] = [SUBCAT_POS; 7];

/// Where [`SUBCATEGORY_POSITIONS`]' tables live in the 1.91 image, by
/// catalog (`0x5069e2..0x506fb0`).
pub const SUBCATEGORY_POSITION_TABLES: [u32; 7] = [
    0x6f3590, 0x6f3510, 0x6f3390, 0x6f32d0, 0x6f3290, 0x6f3350, 0x6f3310,
];

/// Grid geometry inside the 100-px bottom strip (`0x507288`): left = `0x19f`,
/// top = `5`, right = `width - 12`, cell = `45 × 45`.
const GRID_LEFT: i32 = 0x19f;
const GRID_TOP: i32 = 5;
const GRID_RIGHT_MARGIN: i32 = 12;
const GRID_ROWS: usize = 2;

/// Back button x coordinate (`220 - 2`, `0x506765` line `0x507040`).
const BACK_X: i32 = 218;
/// Prev/Next page arrow positions: the previous arrow at `0x6f3610` =
/// `(404, 26)`, the next one at `width - 0x18` (`0x507041`) and the y at
/// `0x6f361c` (`26`).
pub const PREV_ARROW_X: i32 = 404;
pub const ARROW_Y: i32 = 26;
const NEXT_ARROW_MARGIN: i32 = 24;

/// Default button fallback size when UIGraphics art is not loaded (for
/// headless layout tests).
const FALLBACK_BTN: [i32; 2] = [36, 36];

/// All UIGraphics bitmap IDs used by the Buy Mode catalog strip (for
/// `Art::load_optional`).
pub fn resource_ids() -> Vec<i32> {
    let mut ids = vec![
        PREV_ARROW,
        NEXT_ARROW,
        SUBCAT_MISC_PETS,
        SUBCAT_MISC_MAGIC,
        SUBCAT_OTHER,
        SUBCAT_ALL,
        dialog::BACKGROUND,
    ];
    ids.extend(FUNC_CAT_BMPS);
    ids.extend(ROOM_CAT_BMPS);
    ids.extend(ROOM_SUB_BMPS);
    ids.extend(BACK_FUNC_BMPS);
    ids.extend(BACK_ROOM_BMPS);
    ids.extend(DOWNTOWN_CAT_BMPS);
    ids.extend(BACK_DOWNTOWN_BMPS);
    ids.extend(DOWNTOWN_SUB_BMPS);
    ids.extend(VACATION_CAT_BMPS);
    ids.extend(BACK_VACATION_BMPS);
    ids.extend(VACATION_SUB_BMPS);
    ids.extend(COMMUNITY_CAT_BMPS);
    ids.extend(BACK_COMMUNITY_BMPS);
    ids.extend(COMMUNITY_SUB_BMPS);
    ids.extend(STUDIO_CAT_BMPS);
    ids.extend(BACK_STUDIO_BMPS);
    ids.extend(MAGIC_CAT_BMPS);
    ids.extend(BACK_MAGIC_BMPS);
    for cat_bmp in FUNC_CAT_BMPS {
        for sub in 0..4 {
            ids.push(cat_bmp * 10 + sub);
        }
    }
    ids
}
