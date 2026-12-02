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

impl BuyState {
    /// Resets the panel to top-level By-Function categories on the current zone,
    /// as entering Buy Mode does (`0x4cebf4`). The page memory survives:
    /// `0x4cebfc` only clears the inside-a-category flag.
    pub fn reset(&mut self) {
        let zone = self.zone;
        let pages = self.pages;
        *self = Self {
            zone,
            pages,
            ..Self::default()
        };
    }

    /// Forgets every remembered category page (`0x4cfe1c`, and the
    /// controller's construction at `0x4ce1e5..0x4ce25c`).
    pub fn clear_page_memory(&mut self) {
        self.pages = BuyPageMemory::default();
    }

    /// Whether the Buy button pressed in Buy Mode toggles the catalog sort:
    /// `0x53a4c2..0x53a4e0` calls `0x4cf3af` for catalog modes 0 to 2
    /// (residential by room or by function, and Downtown) and skips it for
    /// modes 3 to 6 (Vacation, Old Town, Studio Town and Magic Town). F2
    /// toggles every zone (`0x4d17e5..0x4d181f`).
    pub const fn buy_button_toggles_sort(zone: BuyZone) -> bool {
        matches!(zone, BuyZone::Residential | BuyZone::Downtown)
    }

    /// Switches the active Buy Mode catalog zone, clearing category/selection
    /// state if the zone changed.
    pub fn set_zone(&mut self, zone: BuyZone) {
        if self.zone != zone {
            self.zone = zone;
            self.category = None;
            self.subcategory = 0;
            self.page = 0;
            self.selected = None;
        }
    }

    /// Applies a Buy Mode presentation command (`BuyCategory`,
    /// `BuySubcategory`, `BuyBack`, `BuyPage`). Returns `true` if state
    /// changed.
    pub fn apply(&mut self, command: &Command) -> bool {
        match *command {
            // `0x5064fb..0x5065b1`: set the inside-a-category flag
            // (`0x4cf3c8(1)`), the category (`0x4cf48c` and its per-mode
            // twins, which zero the subcategory only when the category
            // changes) and then subcategory 0 (`0x4cf4c4`/`0x4cf547`/...).
            // Each step reloads the page from the memory (`0x4cf3da`), and
            // the subcategory setter's save writes back the page it just
            // loaded, so the press always lands on the category's
            // subcategory-0 entry and leaves the memory unchanged.
            Command::BuyCategory(cat) if cat < self.zone.category_count() => {
                self.category = Some(cat);
                self.subcategory = 0;
                self.page = self.pages.get(cat, 0);
                self.selected = None;
                true
            }
            // `0x4cf4c4`/`0x4cf547`/`0x4cf6aa`/...: unchanged is a no-op;
            // otherwise remember the current page under the old subcategory,
            // switch, and load the new one's page (`0x4cf3da`, `0x4cf47a`).
            Command::BuySubcategory(sub) if sub < 8 => {
                if self.subcategory == sub {
                    return false;
                }
                match self.category {
                    Some(cat) => {
                        self.pages.set(cat, self.subcategory, self.page);
                        self.subcategory = sub;
                        self.page = self.pages.get(cat, sub);
                    }
                    None => {
                        // Outside a category `0x4cf3da` shows page 0.
                        self.subcategory = sub;
                        self.page = 0;
                    }
                }
                self.selected = None;
                true
            }
            // `0x4cf3c8(0)`: leave the category; `0x4cf3da` shows page 0
            // without remembering the current one.
            Command::BuyBack => {
                if self.category.is_some() {
                    self.category = None;
                    self.page = 0;
                    self.selected = None;
                    true
                } else {
                    false
                }
            }
            // F2 (`0x4d17e5..0x4d181f`) → `0x4cf3af`: swap residential
            // by room/by function, or return a commercial zone to its top
            // level; page 0, nothing remembered. The Buy button skips this
            // on Vacation, Old Town, Studio Town and Magic Town lots
            // ([`BuyState::buy_button_toggles_sort`]).
            Command::BuyToggleSort => {
                if self.zone != BuyZone::Residential {
                    if self.category.is_some() {
                        self.category = None;
                        self.subcategory = 0;
                        self.page = 0;
                        self.selected = None;
                        return true;
                    }
                    return false;
                }
                self.sort = match self.sort {
                    BuySort::ByFunction => BuySort::ByRoom,
                    BuySort::ByRoom => BuySort::ByFunction,
                };
                self.category = None;
                self.subcategory = 0;
                self.page = 0;
                self.selected = None;
                true
            }
            // `0x4cf83f`: remember the page being left under the current
            // category/subcategory, then show the new one.
            Command::BuyPage(delta) => {
                let next = if delta < 0 {
                    self.page.saturating_sub(delta.unsigned_abs() as usize)
                } else {
                    self.page.saturating_add(delta as usize)
                };
                if next != self.page {
                    if let Some(cat) = self.category {
                        self.pages.set(cat, self.subcategory, self.page);
                    }
                    self.page = next;
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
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

/// Catalog popup rating labels loaded from `GameData/UIText.iff STR# 160`
/// (`0x508168` → `0x50845d`, all 20 entries in Complete Collection 1.91).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RatingLabels {
    labels: [String; 20],
}

impl Default for RatingLabels {
    fn default() -> Self {
        Self {
            labels: [
                "Hunger: %d".into(),
                "Comfort: %d".into(),
                "Hygiene: %d".into(),
                "Bladder: %d".into(),
                "Energy: %d".into(),
                "Fun: %d".into(),
                "Room: %d".into(),
                "+ Cooking".into(),
                "+ Mechanical".into(),
                "+ Logic".into(),
                "+ Body".into(),
                "+ Creativity".into(),
                "+ Charisma".into(),
                "+ Study".into(),
                "Can only be used by adults".into(),
                "Can only be used by kids".into(),
                "Group Activity".into(),
                "Can only be used by pets".into(),
                "Can only be used by dogs".into(),
                "Can only be used by cats".into(),
            ],
        }
    }
}

impl RatingLabels {
    /// All 20 localized `STR# 160` rating & restriction labels.
    pub fn labels(&self) -> &[String; 20] {
        &self.labels
    }

    /// Reads `STR# 160` (`0xa0`) from `GameData/UIText.iff`, falling back to
    /// built-in US English strings for any missing entry.
    pub fn load(install: &Install) -> Self {
        let mut out = Self::default();
        let Ok(path) = install.file("GameData/UIText.iff") else {
            return out;
        };
        let Ok(bytes) = std::fs::read(path) else {
            return out;
        };
        let Ok(iff) = Iff::parse(bytes) else {
            return out;
        };
        let Some(chunk) = iff.get(b"STR#", 160) else {
            return out;
        };
        let Ok(table) = StringTable::parse(iff.data(chunk)) else {
            return out;
        };
        let us: Vec<&str> = table
            .entries
            .iter()
            .filter(|e| e.language == US_ENGLISH)
            .map(|e| e.text.as_str())
            .collect();
        for (i, slot) in out.labels.iter_mut().enumerate() {
            if let Some(&text) = us.get(i)
                && !text.is_empty()
            {
                *slot = text.to_owned();
            }
        }
        out
    }

    /// Formats all nonzero motive ratings, set skill flags, user restriction
    /// notice, and group-activity flag for `item` (`0x50845d..0x50878e`).
    pub fn format(&self, item: &BuyItem) -> Vec<String> {
        let mut lines = Vec::new();
        for (i, &val) in item.ratings.iter().enumerate() {
            if val != 0 {
                lines.push(self.labels[i].replace("%d", &val.to_string()));
            }
        }
        for bit in 0..7 {
            if (item.skill_flags & (1u16 << bit)) != 0 {
                lines.push(self.labels[7 + bit].clone());
            }
        }
        if let Some(restriction) = item.usage_restriction {
            lines.push(self.labels[restriction.str160_index()].clone());
        }
        if item.group_activity {
            lines.push(self.labels[16].clone());
        }
        lines
    }
}

/// Buy/Build Mode sell/dispose prompt templates loaded from
/// `GameData/UIText.iff STR# 136` (`0x50a343` → `0x50cb3d` → `0x50cd82`).
///
/// Entries `0..=2` (1-based `1..=3` in `0x50cddd..0x50cde6`) apply to Buy Mode
/// objects (`OBJD + 0x8a == 0`); entries `3..=5` (1-based `4..=6` in
/// `0x50cdf1..0x50ce04`) apply to Build Mode objects (`OBJD + 0x8a != 0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SellLabels {
    /// Entry 0: Buy Mode free disposal (`can_delete && refund == 0`).
    pub dispose: String,
    /// Entry 1: Buy Mode paid sale (`can_delete && refund != 0`).
    pub sell: String,
    /// Entry 2: Buy Mode non-deletable (`!can_delete`).
    pub cannot_delete: String,
    /// Entry 3: Build Mode free disposal (`can_delete && refund == 0`).
    pub build_dispose: String,
    /// Entry 4: Build Mode paid sale (`can_delete && refund != 0`).
    pub build_sell: String,
    /// Entry 5: Build Mode non-deletable (`!can_delete`).
    pub build_cannot_delete: String,
}

impl Default for SellLabels {
    fn default() -> Self {
        let dispose = "Press \"Delete\" or click here \r\nto dispose of %.".to_owned();
        let sell = "Press \"Delete\" or click here \r\nto sell % for $.".to_owned();
        let cannot_delete = "% cannot be deleted.".to_owned();
        Self {
            build_dispose: dispose.clone(),
            build_sell: sell.clone(),
            build_cannot_delete: cannot_delete.clone(),
            dispose,
            sell,
            cannot_delete,
        }
    }
}

impl SellLabels {
    /// Reads `STR# 136` (`0x88`) from `GameData/UIText.iff`, falling back to
    /// built-in US English templates for any missing entry.
    pub fn load(install: &Install) -> Self {
        let Ok(path) = install.file("GameData/UIText.iff") else {
            return Self::default();
        };
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        let Ok(iff) = Iff::parse(bytes) else {
            return Self::default();
        };
        let Some(chunk) = iff.get(b"STR#", 136) else {
            return Self::default();
        };
        let Ok(table) = StringTable::parse(iff.data(chunk)) else {
            return Self::default();
        };
        Self::from_table(&table)
    }

    /// Parses Buy (`0..=2`) and Build (`3..=5`) dispose templates from a
    /// `STR# 136` table, falling back to Buy entries for missing Build entries.
    pub fn from_table(table: &StringTable) -> Self {
        let mut out = Self::default();
        let us: Vec<&str> = table
            .entries
            .iter()
            .filter(|e| e.language == US_ENGLISH)
            .map(|e| e.text.as_str())
            .collect();
        if let Some(&text) = us.first()
            && !text.is_empty()
        {
            out.dispose = text.to_owned();
            out.build_dispose = text.to_owned();
        }
        if let Some(&text) = us.get(1)
            && !text.is_empty()
        {
            out.sell = text.to_owned();
            out.build_sell = text.to_owned();
        }
        if let Some(&text) = us.get(2)
            && !text.is_empty()
        {
            out.cannot_delete = text.to_owned();
            out.build_cannot_delete = text.to_owned();
        }
        if let Some(&text) = us.get(3)
            && !text.is_empty()
        {
            out.build_dispose = text.to_owned();
        }
        if let Some(&text) = us.get(4)
            && !text.is_empty()
        {
            out.build_sell = text.to_owned();
        }
        if let Some(&text) = us.get(5)
            && !text.is_empty()
        {
            out.build_cannot_delete = text.to_owned();
        }
        out
    }

    /// Formats the sell/dispose/cannot-delete prompt lines for `info`
    /// (`0x50a343` → `0x50cb3d`), substituting `%` (`0x6cc78c`) with the
    /// object name (or `"<Unknown>"` when empty, `0x50ce80`) and `$`
    /// (`0x6c10a0`) with the refund as the interface writes money:
    /// `0x50cec3..0x50ced4` asks the app (`[0x6fe90c]`, vtable +4, its locale
    /// at +0x188) to format it through vtable +0x7c, a thunk (`0x5fdc5c`) to
    /// the locale's currency formatter (`0x6007df`,
    /// [`crate::currency::simoleons`]): `$1,250`. The Sims UI font draws `$`
    /// as the Simoleon glyph.
    pub fn format(&self, info: &SellInfo) -> Vec<String> {
        let (dispose, sell, cannot_delete) = if info.is_build_object {
            (
                &self.build_dispose,
                &self.build_sell,
                &self.build_cannot_delete,
            )
        } else {
            (&self.dispose, &self.sell, &self.cannot_delete)
        };
        let template = if !info.can_delete {
            cannot_delete
        } else if info.refund != 0 {
            sell
        } else {
            dispose
        };
        let display_name = if info.name.is_empty() {
            "<Unknown>"
        } else {
            info.name.as_str()
        };
        let price = crate::currency::simoleons(i64::from(info.refund));
        let mut rendered = String::with_capacity(template.len() + display_name.len() + price.len());
        for ch in template.chars() {
            match ch {
                '%' => rendered.push_str(display_name),
                '$' => rendered.push_str(&price),
                other => rendered.push(other),
            }
        }
        rendered
            .split('\n')
            .map(|line| line.trim_end_matches(['\r', ' ']).to_owned())
            .filter(|line| !line.is_empty())
            .collect()
    }
}

/// The Buy popup's first line: the object's name, then its price as the
/// interface writes money ([`crate::currency::simoleons`]: `$1,250`).
pub fn card_header(name: &str, price: i32) -> String {
    format!("{name}    {}", crate::currency::simoleons(i64::from(price)))
}

/// Native `cWinDisposePopup` (`0x66b25c`, `0x50a104..0x50a134`) horizontal
/// origin (`[0x6f3640] = 0xdc = 220`, flush with [`crate::hud::CLUSTER`]).
pub const DISPOSE_POPUP_X: i32 = 220;

/// Native `cWinDisposePopup` isometric thumbnail rectangle (`[0x6f3698] =
/// (0, 0, 168, 100)`, `0xa8 × 0x64`) relative to the popup window origin.
pub const DISPOSE_THUMB_RECT: Rect = Rect::new(0, 0, 168, 100);

/// Native `cWinDisposePopup` text rectangle (`[0x6f3670] = (178, 12, 568, 52)`,
/// `0xb2, 0x0c, 0x238, 0x34`) relative to the popup window origin.
pub const DISPOSE_TEXT_X: i32 = 178;
pub const DISPOSE_TEXT_Y: i32 = 12;

/// Native `cWinDisposePopup` vertical slide-up duration in microseconds
/// (`cWinDisposePopup + 0xe4` linear interpolator, `0x50cf8b..0x50cfc8`).
pub const DISPOSE_SLIDE_DURATION_US: u64 = 150_000;

/// Temporal vertical slide-up animation state for `cWinDisposePopup`
/// (`0x50cf8b..0x50d031`).
///
/// At `clock_us == 0`, always snaps to `0` so headless and pixel-ratchet
/// renders remain 100% bit-exact.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum DisposeSlidePhase {
    #[default]
    Idle,
    Snapped,
    Sliding {
        start_us: u64,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DisposeSlideState {
    phase: DisposeSlidePhase,
}

impl DisposeSlideState {
    /// Resets the slide state (called when the dispose popup hides).
    pub fn reset(&mut self) {
        self.phase = DisposeSlidePhase::Idle;
    }

    /// Snaps the popup directly to its final resting position (`offset = 0`)
    /// when `active` is true (e.g. `GraphicsOptions::interface_effects == false`,
    /// `0x50a7b2`), or resets it when `active` is false.
    pub fn snap(&mut self, active: bool) {
        self.phase = if active {
            DisposeSlidePhase::Snapped
        } else {
            DisposeSlidePhase::Idle
        };
    }

    /// Whether the dispose popup slide-up animation is currently in flight at
    /// `clock_us`. Always `false` when snapped or when `clock_us == 0`.
    pub fn is_animating(&self, clock_us: u64) -> bool {
        if clock_us == 0 {
            return false;
        }
        matches!(
            self.phase,
            DisposeSlidePhase::Sliding { start_us }
                if clock_us.saturating_sub(start_us) < DISPOSE_SLIDE_DURATION_US
        )
    }

    /// Read-only view of the current downward pixel offset (`0..=height`) at
    /// `clock_us` without mutating slide phase.
    pub fn current_offset_y(&self, clock_us: u64, height: i32) -> i32 {
        if height <= 0 {
            return 0;
        }
        match self.phase {
            DisposeSlidePhase::Idle | DisposeSlidePhase::Snapped => 0,
            DisposeSlidePhase::Sliding { start_us } => {
                let elapsed = clock_us.saturating_sub(start_us);
                if elapsed >= DISPOSE_SLIDE_DURATION_US {
                    0
                } else {
                    let remaining = DISPOSE_SLIDE_DURATION_US - elapsed;
                    let frac = remaining as f64 / DISPOSE_SLIDE_DURATION_US as f64;
                    ((f64::from(height) * frac) + 0.5)
                        .floor()
                        .clamp(0.0, f64::from(height)) as i32
                }
            }
        }
    }

    /// Computes the current downward pixel offset (`0..=height`) for
    /// `cWinDisposePopup` at presentation clock `clock_us`.
    ///
    /// A popup opened at `clock_us == 0` snaps directly to `Snapped` so
    /// headless/pixel-ratchet frames draw fully and never jump out of view if
    /// the clock advances to `1 µs` on the next frame.
    pub fn offset_y(&mut self, active: bool, clock_us: u64, height: i32) -> i32 {
        if !active || height <= 0 {
            self.phase = DisposeSlidePhase::Idle;
            return 0;
        }
        if clock_us == 0 {
            if self.phase == DisposeSlidePhase::Idle {
                self.phase = DisposeSlidePhase::Snapped;
            }
            return 0;
        }
        match self.phase {
            DisposeSlidePhase::Idle => {
                self.phase = DisposeSlidePhase::Sliding { start_us: clock_us };
                height
            }
            DisposeSlidePhase::Snapped => 0,
            DisposeSlidePhase::Sliding { start_us } => {
                let elapsed = clock_us.saturating_sub(start_us);
                if elapsed >= DISPOSE_SLIDE_DURATION_US {
                    self.phase = DisposeSlidePhase::Snapped;
                    0
                } else {
                    let remaining = DISPOSE_SLIDE_DURATION_US - elapsed;
                    let frac = remaining as f64 / DISPOSE_SLIDE_DURATION_US as f64;
                    ((f64::from(height) * frac) + 0.5)
                        .floor()
                        .clamp(0.0, f64::from(height)) as i32
                }
            }
        }
    }
}

/// Information about a picked-up existing lot object needed to build the
/// `cWinDisposePopup` (`0x66b25c`, `0x487d7a` → `0x4cf90b` → `0x50a343`)
/// sell/dispose prompt in Buy or Build Mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SellInfo {
    /// Catalog master GUID (or object GUID fallback) for the thumbnail icon.
    pub guid: u32,
    /// Display name of the held object.
    pub name: String,
    /// Depreciated resale value (`0x43219a`).
    pub refund: i32,
    /// Whether `CanDelete` (`0x435440` / `0x423135`) permits deleting/selling.
    pub can_delete: bool,
    /// Whether the object has a nonzero Build Mode kind (`OBJD + 0x8a != 0`,
    /// `0x50cdf1`), selecting `STR# 136` entries `3..=5` instead of `0..=2`.
    pub is_build_object: bool,
}

/// All residential-buyable objects from an install, sorted by `(price, name)`
/// as `0x4cd149` / `0x4cd9a5` orders them.
#[derive(Debug, Clone, Default)]
pub struct BuyCatalog {
    items: Vec<BuyItem>,
    /// Maps each non-master part GUID of a multi-tile object to its master OBJD GUID.
    master_by_part: std::collections::BTreeMap<u32, u32>,
    /// Display names for non-catalog objects (e.g. `room_sort == 0`) read from CTSS/OBJD.
    fallback_names: std::collections::BTreeMap<u32, String>,
    rating_labels: RatingLabels,
    sell_labels: SellLabels,
    /// The category buttons' text (`UIText.iff` STR# 150, 200–207 and
    /// 210, 0x5057a2–0x5058cb), if loaded.
    category_labels: Option<BuyLabels>,
}

/// OBJD byte offsets read by `0x4cb8e7..0x4cbaa8` and `0x457a36`; the words
/// the catalog builder reads are [`sims_content::BuyDefinition`]'s.
const OBJD_PRICE: usize = 0x24;
const OBJD_ROOM_SORT: usize = 0x4e;
const OBJD_FUNC_SORT: usize = 0x50;
const OBJD_BUILD_TYPE: usize = 0x8a;
const OBJD_RATING_BASE: usize = 0xa4;
const OBJD_RATING_SKILLS: usize = 0xb2;
const OBJD_FUNC_SUBSORT: usize = 0xbc;
const OBJD_DOWNTOWN_SORT: usize = 0xbe;
const OBJD_VACATION_SORT: usize = 0xc2;
const OBJD_COMMUNITY_SORT: usize = 0xc6;
const OBJD_STUDIO_SORT: usize = 0xce;
const OBJD_MAGIC_SORT: usize = 0xd0;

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

/// Screen-x and strip-relative-y button origins from `0x6f3510..0x6f361c`.
const FUNC_CAT_POS: [[i32; 2]; 8] = [
    [242, 8],
    [279, 16],
    [322, 1],
    [369, 4],
    [241, 61],
    [285, 59],
    [322, 55],
    [364, 64],
];

const ROOM_CAT_POS: [[i32; 2]; 8] = [
    [242, 7],
    [281, 3],
    [323, 7],
    [361, 4],
    [239, 53],
    [284, 59],
    [322, 55],
    [364, 64],
];

const COMMERCIAL_CAT_POS: [[i32; 2]; 5] = [
    ROOM_CAT_POS[0],
    ROOM_CAT_POS[1],
    ROOM_CAT_POS[2],
    ROOM_CAT_POS[3],
    ROOM_CAT_POS[7],
];

const SUBCAT_POS: [[i32; 2]; 8] = [
    [251, 10],
    [289, 10],
    [327, 10],
    [365, 10],
    [251, 58],
    [289, 58],
    [327, 58],
    [365, 58],
];

/// Grid geometry inside the 100-px bottom strip (`0x507288`): left = `0x19f`,
/// top = `5`, right = `width - 12`, cell = `45 × 45`.
const GRID_LEFT: i32 = 0x19f;
const GRID_TOP: i32 = 5;
const GRID_RIGHT_MARGIN: i32 = 12;
const GRID_ROWS: usize = 2;

/// Back button x coordinate (`220 - 2`, `0x506765` line `0x507040`).
const BACK_X: i32 = 218;
/// Prev/Next page arrow positions (`0x6f3610` = `(404, 26)`).
const PREV_ARROW_X: i32 = 404;
const ARROW_Y: i32 = 26;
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

impl BuyCatalog {
    /// Builds the residential Buy Mode catalog from `index` and `catalog`
    /// (`0x4cd149`, `0x4cd9a5`).
    ///
    /// Which definitions the catalog lists, and their name and description,
    /// are [`Catalog::buy_entries`]'s (`0x4cd81a..0x4cd8ab`, `0x457d3b`),
    /// for the GUID's registered definition. Of those, it keeps the ones
    /// with any residential or commercial sort word (`0x4cb905..0x4cbaa8`).
    /// Every other definition but a person or a non-master tile keeps its
    /// catalog name for [`Self::display_for_object`].
    pub fn load(index: &Index, catalog: &Catalog) -> Self {
        let mut items = Vec::new();
        let mut fallback_names = BTreeMap::new();
        // A multi-tile object's master GUID by (file, master ID), and each
        // part's (GUID, file, master ID). Where one file has two masters
        // with an ID, the greater GUID wins, as when files were read GUID
        // by GUID.
        let mut master_guids: BTreeMap<(usize, u16), u32> = BTreeMap::new();
        let mut part_masters: Vec<(u32, usize, u16)> = Vec::new();
        // The GUIDs each definition is registered under (`by_guid`), in
        // ascending order. `Catalog::build` gives each definition at most
        // its own GUID, but every entry is honored, as reading the files
        // GUID by GUID did.
        let mut guids_of: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        for (&guid, &object) in &catalog.by_guid {
            guids_of.entry(object).or_default().push(guid);
        }
        // One pass over the object files: `buy_entries` decides the listing
        // and text, and shows each definition in its open file so the
        // catalog's own words are read from the same parse. It reports
        // unreadable files as diagnostics and leaves them out, as reading
        // them here would.
        let _ = catalog.buy_entries_visiting(index, US_ENGLISH, |visit| {
            // Only a GUID's registered definition.
            let Some(guids) = guids_of.get(&visit.object) else {
                return;
            };
            let resource = catalog.objects[visit.object].resource;
            for &guid in guids {
                let iff = visit.iff;
                let chunk = visit.chunk;
                let definition = *visit.definition;
                let data = iff.data(chunk);
                if definition.master != 0 {
                    if definition.is_master() {
                        master_guids
                            .entry((resource, definition.master))
                            .and_modify(|g: &mut u32| *g = (*g).max(guid))
                            .or_insert(guid);
                    } else {
                        part_masters.push((guid, resource, definition.master));
                    }
                }
                // 0x4575b8, 0x4575d2: never a non-master tile or a person.
                if definition.eligibility() == BuyEligibility::Excluded {
                    continue;
                }
                // 0x4cb905..0x4cbaa8: keep the object whenever any residential
                // (`+0x4e` room or `+0x50` function) or expansion commercial
                // catalog sort word is nonzero.
                let room_sort = read_i16(data, OBJD_ROOM_SORT) as u16;
                let function_sort = read_i16(data, OBJD_FUNC_SORT) as u16;
                let downtown_sort = read_i16(data, OBJD_DOWNTOWN_SORT) as u16;
                let vacation_sort = read_i16(data, OBJD_VACATION_SORT) as u16;
                let community_sort = read_i16(data, OBJD_COMMUNITY_SORT) as u16;
                let studio_sort = read_i16(data, OBJD_STUDIO_SORT) as u16;
                let magic_sort = read_i16(data, OBJD_MAGIC_SORT) as u16;
                let any_sort = room_sort
                    | function_sort
                    | downtown_sort
                    | vacation_sort
                    | community_sort
                    | studio_sort
                    | magic_sort;
                let (raw_name, description) = match visit.entry {
                    Some(entry) if any_sort != 0 => (
                        entry.text.name.clone(),
                        decode_text(&entry.text.description),
                    ),
                    listing => {
                        let cats = iff.get(b"CATS", definition.strings).map(|c| iff.data(c));
                        let ctss = iff
                            .get(b"CTSS", definition.strings)
                            .map(|c| (iff.data(c), iff.resource_flags(c)));
                        match CatalogText::read(
                            cats,
                            ctss,
                            iff.label_bytes(chunk),
                            US_ENGLISH,
                            false,
                        ) {
                            Ok(text) => {
                                fallback_names.insert(guid, decode_text(&text.name));
                                continue;
                            }
                            // Unreadable text takes the native empty-name
                            // rule: `*` and the OBJD label.
                            Err(_) => {
                                let mut name = b"*".to_vec();
                                name.extend_from_slice(iff.label_bytes(chunk));
                                // `buy_entries` leaves out a definition whose
                                // catalog text it cannot read, so a damaged
                                // CATS or CTSS would hide a buyable object.
                                // List one that has a sort word and graphics,
                                // a master, or an interaction table, as the
                                // earlier rule did; damaged text never lists
                                // an object that would not be listed anyway.
                                let buyable = definition.eligibility() == BuyEligibility::Listed
                                    || definition.interactions > 0;
                                if listing.is_none() && any_sort != 0 && buyable {
                                    (name, String::new())
                                } else {
                                    fallback_names.insert(guid, decode_text(&name));
                                    continue;
                                }
                            }
                        }
                    }
                };
                let price = i32::from(read_i16(data, OBJD_PRICE));
                let function_subsort = read_i16(data, OBJD_FUNC_SUBSORT) as u16;
                let build_mode_type = read_i16(data, OBJD_BUILD_TYPE);
                let mut ratings = [0i16; 7];
                for (i, slot) in ratings.iter_mut().enumerate() {
                    *slot = read_i16(data, OBJD_RATING_BASE + i * 2);
                }
                let skill_flags = read_i16(data, OBJD_RATING_SKILLS) as u16;
                let (usage_restriction, group_activity) =
                    read_ttab_usage(iff, definition.interactions);
                items.push((
                    raw_name.clone(),
                    BuyItem {
                        guid,
                        price,
                        name: decode_text(&raw_name),
                        description,
                        room_sort,
                        function_sort,
                        function_subsort,
                        downtown_sort,
                        vacation_sort,
                        community_sort,
                        studio_sort,
                        magic_sort,
                        build_mode_type,
                        ratings,
                        skill_flags,
                        usage_restriction,
                        group_activity,
                    },
                ));
            }
        });
        let master_by_part = part_masters
            .into_iter()
            .filter_map(|(part, file, master)| Some((part, *master_guids.get(&(file, master))?)))
            .collect();

        // 0x4cd9a5 -> 0x430100 -> memcmp (0x6363e0): sort by price ascending,
        // then raw catalog name bytes (Windows-1252) ascending, then GUID.
        items.sort_by(|(raw_a, a), (raw_b, b)| {
            a.price
                .cmp(&b.price)
                .then_with(|| raw_a.cmp(raw_b))
                .then_with(|| a.guid.cmp(&b.guid))
        });

        Self {
            items: items.into_iter().map(|(_, item)| item).collect(),
            master_by_part,
            fallback_names,
            rating_labels: RatingLabels::default(),
            sell_labels: SellLabels::default(),
            category_labels: None,
        }
    }

    /// Attaches localized `UIText.iff STR# 160` rating labels to this catalog.
    pub fn with_rating_labels(mut self, rating_labels: RatingLabels) -> Self {
        self.rating_labels = rating_labels;
        self
    }

    /// Attaches the category buttons' text ([`BuyLabels`], `UIText.iff`
    /// STR# 150, 200–207 and 210) to this catalog. Without it the buttons
    /// have no label.
    pub fn with_category_labels(mut self, labels: BuyLabels) -> Self {
        self.category_labels = Some(labels);
        self
    }

    /// The text 0x506765 gives category button `column` (STR# 150 column,
    /// or subcategory slot inside a category) for `state`'s zone, sort and
    /// open category, or an empty string without [`BuyLabels`].
    pub fn category_label(&self, state: &BuyState, column: usize) -> String {
        let Some(labels) = &self.category_labels else {
            return String::new();
        };
        let catalog = state.zone.catalog(state.sort);
        // +0x46c is nonzero inside a category; the function row is the open
        // category (by function).
        let (subcatalog, row) = match state.category {
            Some(category) => (1, category),
            None => (0, 0),
        };
        decode_text(labels.label(catalog, subcatalog, row, column))
    }

    /// Attaches localized `UIText.iff STR# 136` sell prompt labels to this catalog.
    pub fn with_sell_labels(mut self, sell_labels: SellLabels) -> Self {
        self.sell_labels = sell_labels;
        self
    }

    /// Constructs a catalog from explicit items (for unit tests).
    pub fn from_items(mut items: Vec<BuyItem>) -> Self {
        items.sort_by(|a, b| {
            a.price
                .cmp(&b.price)
                .then_with(|| cp1252_bytes(&a.name).cmp(&cp1252_bytes(&b.name)))
                .then_with(|| a.guid.cmp(&b.guid))
        });
        Self {
            items,
            master_by_part: std::collections::BTreeMap::new(),
            fallback_names: std::collections::BTreeMap::new(),
            rating_labels: RatingLabels::default(),
            sell_labels: SellLabels::default(),
            category_labels: None,
        }
    }

    /// Looks up an item by its catalog master GUID.
    pub fn get(&self, guid: u32) -> Option<&BuyItem> {
        self.items.iter().find(|item| item.guid == guid)
    }

    /// Resolves any multi-tile part GUID to its master OBJD GUID, returning
    /// `guid` unchanged for single-tile or master GUIDs.
    pub fn master_guid(&self, guid: u32) -> u32 {
        self.master_by_part.get(&guid).copied().unwrap_or(guid)
    }

    /// Looks up the catalog master [`BuyItem`] for either a master GUID or any
    /// non-master part GUID of a multi-tile object.
    pub fn get_for_object(&self, guid: u32) -> Option<&BuyItem> {
        self.get(self.master_guid(guid))
    }

    /// Resolves the master GUID and display name of any object GUID (buyable
    /// catalog items and non-catalog objects alike).
    pub fn display_for_object(&self, guid: u32) -> (u32, String) {
        let master = self.master_guid(guid);
        if let Some(item) = self.get(master) {
            return (item.guid, item.name.clone());
        }
        let name = self
            .fallback_names
            .get(&master)
            .or_else(|| self.fallback_names.get(&guid))
            .cloned()
            .unwrap_or_default();
        (master, name)
    }

    /// Every buyable item across residential and commercial catalogs in sort order.
    pub fn all(&self) -> &[BuyItem] {
        &self.items
    }

    /// All catalog items available in `zone` (i.e. with a nonzero sort word
    /// for that zone), preserving `(price, raw_name, guid)` catalog sort order.
    pub fn items_for_zone(&self, zone: BuyZone) -> Vec<&BuyItem> {
        self.items
            .iter()
            .filter(|item| item.sort_word(zone) != 0)
            .collect()
    }

    /// Items matching the current `(zone, sort, category, subcategory)`
    /// selection (`0x507288`, `0x4cb8e7..0x4cbaa8`).
    pub fn filtered(&self, state: &BuyState) -> Vec<&BuyItem> {
        let Some(cat) = state.category else {
            return Vec::new();
        };
        if cat >= state.zone.category_count() || state.subcategory >= 8 {
            return Vec::new();
        }
        match state.zone {
            BuyZone::Residential => match state.sort {
                // The fill loop (`0x5077bb..0x5079b2`) first requires a
                // nonzero room word (`0x4cb905` at `0x5078a3`), then the
                // function bit and subsort (`0x4cb93b`).
                BuySort::ByFunction => {
                    let cat_bit = FUNCTION_BITS[cat];
                    let sub_mask = FUNCTION_SUB_MASKS[state.subcategory];
                    self.items
                        .iter()
                        .filter(|item| {
                            item.room_sort != 0
                                && (item.function_sort & cat_bit) != 0
                                && ((item.function_subsort & sub_mask) != 0
                                    || (sub_mask == 0xff && item.function_subsort == 0))
                        })
                        .collect()
                }
                BuySort::ByRoom => {
                    let room_bit = ROOM_BITS[cat];
                    let func_bit = FUNCTION_BITS[state.subcategory];
                    self.items
                        .iter()
                        .filter(|item| {
                            (item.room_sort & room_bit) != 0 && (item.function_sort & func_bit) != 0
                        })
                        .collect()
                }
            },
            // Every commercial zone: zone word & category bit (`0x4cb9cd`),
            // then function word & subcategory bit (`0x4cb91d` at
            // `0x5078f4`). Subcategory 7 has no "function word == 0"
            // fallback; that belongs to the residential subsort (`0x4cb93b`).
            zone => {
                let cat_bit = COMMERCIAL_BITS[cat];
                let func_bit = FUNCTION_BITS[state.subcategory];
                self.items
                    .iter()
                    .filter(|item| {
                        (item.sort_word(zone) & cat_bit) != 0
                            && (item.function_sort & func_bit) != 0
                    })
                    .collect()
            }
        }
    }
}

/// One laid-out element of the Buy Mode catalog strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuyWidget {
    pub rect: Rect,
    pub kind: BuyWidgetKind,
    pub command: Option<Command>,
    /// A category button's text ([`BuyCatalog::category_label`]), shown
    /// while the pointer is over it; empty for other widgets.
    pub label: String,
}

/// How a [`BuyWidget`] draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuyWidgetKind {
    /// A 4-cell UIGraphics button (normal, down/selected, hover, disabled).
    Button {
        id: i32,
        selected: bool,
        enabled: bool,
    },
    /// A 45×45 catalog thumbnail cell (`kCatalogTemplate` 4300 + object thumb).
    Slot {
        guid: u32,
        selected: bool,
        affordable: bool,
    },
}

/// Laid-out Buy Mode strip widgets, optional popup card, and optional sell
/// prompt (`0x487d7a` → `0x4cf90b` → `0x50a343`).
#[derive(Debug, Clone, Default)]
pub struct BuyLayout {
    pub widgets: Vec<BuyWidget>,
    pub popup: Option<PopupCard>,
    pub sell_prompt: Option<SellPrompt>,
    pub page: usize,
    pub total_pages: usize,
}

/// Selected item's popup description card (`cWinCatalogPopup`, `0x508342`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PopupCard {
    pub rect: Rect,
    pub guid: u32,
    pub name: String,
    pub price: i32,
    pub description: String,
    /// Formatted motive/skill rating entries (`0x50845d`, `STR# 160`).
    pub ratings: Vec<String>,
}

/// Active sell/dispose/cannot-delete prompt shown in the Buy Mode catalog strip
/// while holding an existing lot object (`0x487d7a` → `0x4cf90b` → `0x50a343`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SellPrompt {
    pub rect: Rect,
    pub guid: u32,
    pub name: String,
    pub refund: i32,
    pub can_delete: bool,
    pub lines: Vec<String>,
}

impl BuyLayout {
    /// Whether any interactive Buy Mode strip widget (or the active sell
    /// prompt target) covers `point`.
    /// The popup card is informational and mouse-transparent so moving into
    /// the house view immediately activates the placement tool (`0x487d3d`).
    pub fn covers(&self, point: [i32; 2]) -> bool {
        self.widgets
            .iter()
            .any(|w| w.rect.contains(point[0], point[1]))
            || self
                .sell_prompt
                .as_ref()
                .is_some_and(|p| p.rect.contains(point[0], point[1]))
    }

    /// Command emitted by pressing `point` inside the Buy Mode strip, if any.
    pub fn press(&self, point: [i32; 2]) -> Option<Command> {
        self.widgets
            .iter()
            .rev()
            .find(|w| w.rect.contains(point[0], point[1]))
            .and_then(|w| w.command.clone())
    }
}

/// Lays out the Buy Mode strip widgets and popup card for a canvas of `size`
/// (`0x506765`, `0x507288`, `0x508342`).
pub fn layout(
    size: [i32; 2],
    catalog: &BuyCatalog,
    state: &BuyState,
    art: &Art,
    available_funds: i32,
) -> BuyLayout {
    layout_with_sell(size, catalog, state, art, available_funds, None)
}

/// Lays out `cWinDisposePopup` (`0x66b25c`, `0x50a104..0x50a134`) for a canvas
/// of `size`, positioned at `([0x6f3640] = 220, height - 100)` spanning
/// `(width - 220) × 100` for either Buy Mode or Build Mode.
pub fn layout_dispose_popup(size: [i32; 2], labels: &SellLabels, info: &SellInfo) -> SellPrompt {
    let [width, height] = size.map(|v| v.clamp(0, 1 << 15));
    let strip_y = height - STRIP;
    let prompt_x = DISPOSE_POPUP_X.min(width);
    let prompt_w = (width - prompt_x).max(0);
    SellPrompt {
        rect: Rect::new(prompt_x, strip_y, prompt_w, STRIP),
        guid: info.guid,
        name: info.name.clone(),
        refund: info.refund,
        can_delete: info.can_delete,
        lines: labels.format(info),
    }
}

/// Lays out the Buy Mode strip widgets, popup card, or active Hand Tool
/// `cWinDisposePopup` (`0x487d7a` → `0x4cf90b` → `0x50a343`) for `size`.
pub fn layout_with_sell(
    size: [i32; 2],
    catalog: &BuyCatalog,
    state: &BuyState,
    art: &Art,
    available_funds: i32,
    sell: Option<&SellInfo>,
) -> BuyLayout {
    let [width, height] = size.map(|v| v.clamp(0, 1 << 15));
    let strip_y = height - STRIP;
    if let Some(info) = sell {
        return BuyLayout {
            widgets: Vec::new(),
            popup: None,
            sell_prompt: Some(layout_dispose_popup(size, &catalog.sell_labels, info)),
            page: state.page,
            total_pages: 0,
        };
    }
    let btn_size = |id: i32| -> [i32; 2] {
        art.cell(id, 4, 0)
            .map(|img| [img.width as i32, img.height as i32])
            .unwrap_or(FALLBACK_BTN)
    };
    let mut widgets = Vec::new();
    let mut page = state.page;
    let mut total_pages = 0;

    match state.category {
        None => {
            if state.zone == BuyZone::Residential {
                let (bmps, coords) = match state.sort {
                    BuySort::ByFunction => (&FUNC_CAT_BMPS, &FUNC_CAT_POS),
                    BuySort::ByRoom => (&ROOM_CAT_BMPS, &ROOM_CAT_POS),
                };
                for i in 0..8 {
                    let id = bmps[i];
                    let [w, h] = btn_size(id);
                    widgets.push(BuyWidget {
                        rect: Rect::new(coords[i][0], strip_y + coords[i][1], w, h),
                        kind: BuyWidgetKind::Button {
                            id,
                            selected: false,
                            enabled: true,
                        },
                        command: Some(Command::BuyCategory(i)),
                        label: catalog.category_label(state, i),
                    });
                }
            } else {
                // 0x506765 hides root buttons 4 to 6 on a commercial lot
                // (`BuyLabels::shown`): its five buttons are columns 0 to 3
                // and 7, the bits of `COMMERCIAL_BITS`.
                let bmps = commercial_cat_bmps(state.zone);
                let columns = state.zone.root_columns();
                for (i, (&id, &column)) in bmps.iter().zip(&columns).enumerate() {
                    let [w, h] = btn_size(id);
                    let pos = COMMERCIAL_CAT_POS[i];
                    widgets.push(BuyWidget {
                        rect: Rect::new(pos[0], strip_y + pos[1], w, h),
                        kind: BuyWidgetKind::Button {
                            id,
                            selected: false,
                            enabled: true,
                        },
                        command: Some(Command::BuyCategory(i)),
                        label: catalog.category_label(state, column),
                    });
                }
            }
        }
        Some(cat) if cat < state.zone.category_count() => {
            let back_id = match state.zone {
                BuyZone::Residential => match state.sort {
                    BuySort::ByFunction => BACK_FUNC_BMPS[cat],
                    BuySort::ByRoom => BACK_ROOM_BMPS[cat],
                },
                zone => commercial_back_bmps(zone)[cat],
            };
            let [bw, bh] = btn_size(back_id);
            widgets.push(BuyWidget {
                rect: Rect::new(BACK_X, strip_y + (STRIP - bh) / 2, bw, bh),
                kind: BuyWidgetKind::Button {
                    id: back_id,
                    selected: false,
                    enabled: true,
                },
                command: Some(Command::BuyBack),
                label: String::new(),
            });

            for sub in 0..8 {
                let bmp = match state.zone {
                    BuyZone::Residential => match state.sort {
                        BuySort::ByFunction => match sub {
                            0..=3 => Some(FUNC_CAT_BMPS[cat] * 10 + sub as i32),
                            4 if cat == 7 => Some(SUBCAT_MISC_PETS),
                            5 if cat == 7 => Some(SUBCAT_MISC_MAGIC),
                            4 | 5 => None,
                            6 => Some(SUBCAT_OTHER),
                            _ => Some(SUBCAT_ALL),
                        },
                        BuySort::ByRoom => Some(ROOM_SUB_BMPS[sub]),
                    },
                    zone => Some(commercial_sub_bmps(zone)[sub]),
                };
                let Some(id) = bmp else {
                    continue;
                };
                let [w, h] = btn_size(id);
                widgets.push(BuyWidget {
                    rect: Rect::new(SUBCAT_POS[sub][0], strip_y + SUBCAT_POS[sub][1], w, h),
                    kind: BuyWidgetKind::Button {
                        id,
                        selected: state.subcategory == sub,
                        enabled: true,
                    },
                    command: Some(Command::BuySubcategory(sub)),
                    label: catalog.category_label(state, sub),
                });
            }

            let items = catalog.filtered(state);
            let grid_right = width - GRID_RIGHT_MARGIN;
            let cell = CELL as i32;
            let cols = ((grid_right - GRID_LEFT) / cell).max(1) as usize;
            let per_page = cols * GRID_ROWS;
            total_pages = if items.is_empty() {
                0
            } else {
                items.len().div_ceil(per_page)
            };
            if total_pages > 0 {
                page = page.min(total_pages - 1);
            } else {
                page = 0;
            }
            let start = page * per_page;
            for (slot, item) in items.iter().skip(start).take(per_page).enumerate() {
                let col = (slot % cols) as i32;
                let row = (slot / cols) as i32;
                let rect = Rect::new(
                    GRID_LEFT + col * cell,
                    strip_y + GRID_TOP + row * cell,
                    cell,
                    cell,
                );
                widgets.push(BuyWidget {
                    rect,
                    kind: BuyWidgetKind::Slot {
                        guid: item.guid,
                        selected: state.selected == Some(item.guid),
                        affordable: item.price <= available_funds,
                    },
                    command: Some(Command::BuyItem(item.guid)),
                    label: String::new(),
                });
            }

            if page > 0 {
                let [aw, ah] = btn_size(PREV_ARROW);
                widgets.push(BuyWidget {
                    rect: Rect::new(PREV_ARROW_X, strip_y + ARROW_Y, aw, ah),
                    kind: BuyWidgetKind::Button {
                        id: PREV_ARROW,
                        selected: false,
                        enabled: true,
                    },
                    command: Some(Command::BuyPage(-1)),
                    label: String::new(),
                });
            }
            if start + per_page < items.len() {
                let [aw, ah] = btn_size(NEXT_ARROW);
                widgets.push(BuyWidget {
                    rect: Rect::new(width - NEXT_ARROW_MARGIN, strip_y + ARROW_Y, aw, ah),
                    kind: BuyWidgetKind::Button {
                        id: NEXT_ARROW,
                        selected: false,
                        enabled: true,
                    },
                    command: Some(Command::BuyPage(1)),
                    label: String::new(),
                });
            }
        }
        _ => {}
    }

    let popup = state
        .selected
        .and_then(|guid| catalog.get(guid))
        .map(|item| {
            let card_x = 240.min(width);
            let card_w = (width - card_x).max(0);
            let ratings = catalog.rating_labels.format(item);
            // Native `0x50845d` places each formatted STR# 160 rating on its
            // own line and expands the popup card height past 127 px to fit
            // wrapped description lines plus all rating lines.
            let max_w = (card_w - 190).max(40);
            let card_h = if let Some(font) = art.font(10) {
                let desc_lines = if item.description.is_empty() {
                    0
                } else {
                    font.wrap(&item.description, max_w).len() as i32
                };
                let rating_lines: i32 = ratings
                    .iter()
                    .map(|r| font.wrap(r, max_w).len() as i32)
                    .sum();
                let line_step = font.line_height + 2;
                let ratings_gap = if desc_lines > 0 && rating_lines > 0 {
                    4
                } else {
                    0
                };
                let needed = 32 + (desc_lines + rating_lines) * line_step + ratings_gap + 10;
                needed.max(127).min(strip_y.max(0))
            } else {
                127.min(strip_y.max(0))
            };
            PopupCard {
                rect: Rect::new(card_x, (strip_y - card_h).max(0), card_w, card_h),
                guid: item.guid,
                name: item.name.clone(),
                price: item.price,
                description: item.description.clone(),
                ratings,
            }
        });

    BuyLayout {
        widgets,
        popup,
        sell_prompt: None,
        page,
        total_pages,
    }
}

/// Draws the authentic `cWinDisposePopup` (`0x66b25c`, `0x50cc85..0x50d040`)
/// window into `frame` at vertical slide offset `slide_offset_y` (`0` = fully
/// visible, `height` = hidden below the bottom edge).
///
/// Mirrors the 1.91 layout:
/// - Own `kUniversalCPBkg` (`4910`, `hud::id::STRIP`) window surface across
///   `prompt.rect` (`x = 220`, `y = height - 100`, `width = frame_w - 220`,
///   `height = 100`), with a navy + bevel fallback when art is absent.
/// - Isometric object preview (`0x4e52e4` → `0x4384c8`) centered inside
///   [`DISPOSE_THUMB_RECT`] (`(0, 0, 168, 100)`, `[0x6f3698]`), falling back
///   to the catalog icon/thumbnail.
/// - Formatted `STR# 136` prompt text in 10pt font inside `[0x6f3670]`
///   starting at `(prompt.rect.x + 178, prompt.rect.y + 12 + slide_offset_y)`.
pub fn draw_dispose_popup(
    frame: &mut Frame,
    art: &Art,
    thumbnails: &Thumbnails,
    prompt: &SellPrompt,
    slide_offset_y: i32,
) {
    let r = prompt.rect;
    let y_off = slide_offset_y.clamp(0, r.height.max(0));
    let vis_h = (r.height - y_off).max(0);
    if r.width <= 0 || vis_h <= 0 {
        return;
    }
    let dst_y = r.y + y_off;
    let clip_bottom = r.y + r.height;

    // 1. Own `cWinDisposePopup` window background (`0x50cc85..0x50ccdb`,
    // `kUniversalCPBkg` / `hud::id::STRIP` `4910`).
    if let Some(bg) = art.image(crate::hud::id::STRIP) {
        let bw = i32::try_from(bg.width).unwrap_or(0);
        let bh = i32::try_from(bg.height).unwrap_or(0);
        let draw_h = bh.min(vis_h);
        if bw > 0 && draw_h > 0 {
            if r.width > bw && bw > 16 {
                const RIGHT_BEZEL: i32 = 8;
                let body_w = bw - RIGHT_BEZEL;
                frame.draw(bg, Rect::new(0, 0, body_w, draw_h), [r.x, dst_y]);
                let left = i64::from(r.x);
                let fill_col = bw - 16;
                let start = i64::from(body_w).max(-left);
                let end = i64::from(r.width - RIGHT_BEZEL).min(i64::from(frame.width()) - left);
                for x in start..end {
                    frame.draw(
                        bg,
                        Rect::new(fill_col, 0, 1, draw_h),
                        [(left + x) as i32, dst_y],
                    );
                }
                frame.draw(
                    bg,
                    Rect::new(body_w, 0, RIGHT_BEZEL, draw_h),
                    [r.x.saturating_add(r.width - RIGHT_BEZEL), dst_y],
                );
            } else {
                frame.draw(bg, Rect::new(0, 0, bw.min(r.width), draw_h), [r.x, dst_y]);
            }
        }
    } else {
        // Headless / open-pack fallback window when UIGraphics art is absent.
        let vis_rect = Rect::new(r.x, dst_y, r.width, vis_h);
        frame.fill(vis_rect, [20, 32, 92]);
        let border = [120, 148, 212];
        frame.fill(Rect::new(r.x, dst_y, r.width, 2.min(vis_h)), border);
        frame.fill(Rect::new(r.x, dst_y, 2.min(r.width), vis_h), border);
        if r.width >= 2 {
            frame.fill(Rect::new(r.x + r.width - 2, dst_y, 2, vis_h), border);
        }
    }

    // 2. Isometric preview centered in `[0x6f3698]` `(0, 0, 168, 100)`.
    let thumb_w = DISPOSE_THUMB_RECT.width.min(r.width).max(1);
    let thumb_h = DISPOSE_THUMB_RECT.height.min(r.height).max(1);
    let thumb_x = r.x + DISPOSE_THUMB_RECT.x;
    let draw_clipped =
        |frame: &mut Frame, img: &sims_formats::bitmap::Image, src: Rect, dx: i32, dy: i32| {
            let max_h = (clip_bottom - dy).min(src.height);
            if max_h > 0 && src.width > 0 {
                frame.draw(img, Rect::new(src.x, src.y, src.width, max_h), [dx, dy]);
            }
        };
    if let Some(pic) = thumbnails.balloon_picture(prompt.guid, None, thumb_w, thumb_h) {
        let draw_w = (pic.width as i32).min(thumb_w);
        let draw_h = (pic.height as i32).min(thumb_h);
        let src_x = ((pic.width as i32 - draw_w) / 2).max(0);
        let src_y = ((pic.height as i32 - draw_h) / 2).max(0);
        let dx = thumb_x + (thumb_w - draw_w) / 2;
        let dy = dst_y + (thumb_h - draw_h) / 2;
        draw_clipped(frame, pic, Rect::new(src_x, src_y, draw_w, draw_h), dx, dy);
    } else if let Some(icon) = thumbnails.icon(art, prompt.guid) {
        let draw_w = (icon.width as i32).min(thumb_w);
        let draw_h = (icon.height as i32).min(thumb_h);
        let src_y = ((icon.height as i32 - draw_h) / 2).max(0);
        let dx = thumb_x + (thumb_w - draw_w) / 2;
        let dy = dst_y + ((thumb_h - draw_h) / 2).max(0);
        draw_clipped(frame, &icon, Rect::new(0, src_y, draw_w, draw_h), dx, dy);
    } else if let Some(thumb) = thumbnails
        .item(prompt.guid)
        .and_then(|i| i.thumbnail.as_ref())
    {
        let half = if thumb.width > CELL {
            thumb.width / 2
        } else {
            thumb.width
        };
        let draw_w = (half as i32).min(thumb_w);
        let draw_h = (thumb.height as i32).min(thumb_h);
        let dx = thumb_x + (thumb_w - draw_w) / 2;
        let dy = dst_y + ((thumb_h - draw_h) / 2).max(0);
        draw_clipped(frame, thumb, Rect::new(0, 0, draw_w, draw_h), dx, dy);
    }

    // 3. Formatted `STR# 136` prompt text in `[0x6f3670]` `(178, 12, 568, 52)`.
    if let Some(font) = art.font(10) {
        let text_x = r.x + DISPOSE_TEXT_X;
        let max_w = (r.width - DISPOSE_TEXT_X - 12).max(40);
        let mut wrapped = Vec::new();
        for line in &prompt.lines {
            wrapped.extend(font.wrap(line, max_w));
        }
        let line_step = 19;
        let mut y = dst_y + DISPOSE_TEXT_Y;
        for line in wrapped {
            if y + font.line_height <= clip_bottom {
                font.draw(frame, &line, [text_x, y], [235, 240, 255]);
            }
            y += line_step;
        }
    }
}

/// Draws the Buy Mode strip widgets, active sell prompt, and selected item
/// popup card into `frame`.
pub fn draw(
    frame: &mut Frame,
    art: &Art,
    thumbnails: &Thumbnails,
    layout: &BuyLayout,
    pointer: Option<[i32; 2]>,
) {
    draw_with_slide(frame, art, thumbnails, layout, pointer, 0);
}

/// Like [`draw`], passing a vertical `slide_offset_y` (`0..=STRIP`) for
/// `cWinDisposePopup`'s slide-up animation (`0x50cf8b..0x50d031`).
pub fn draw_with_slide(
    frame: &mut Frame,
    art: &Art,
    thumbnails: &Thumbnails,
    layout: &BuyLayout,
    pointer: Option<[i32; 2]>,
    slide_offset_y: i32,
) {
    if let Some(prompt) = &layout.sell_prompt {
        draw_dispose_popup(frame, art, thumbnails, prompt, slide_offset_y);
        return;
    }

    for widget in &layout.widgets {
        let hovered = pointer.is_some_and(|[px, py]| widget.rect.contains(px, py));
        match widget.kind {
            BuyWidgetKind::Button {
                id,
                selected,
                enabled,
            } => {
                let cell = if !enabled {
                    3
                } else if selected {
                    1
                } else if hovered {
                    2
                } else {
                    0
                };
                if let Some(img) = art.cell(id, 4, cell) {
                    frame.draw_all(&img, [widget.rect.x, widget.rect.y]);
                }
            }
            BuyWidgetKind::Slot {
                guid,
                selected,
                affordable,
            } => {
                let cell = if !affordable {
                    3
                } else if selected {
                    1
                } else if hovered {
                    2
                } else {
                    0
                };
                if let Some(bg) = art.cell(TEMPLATE, 4, cell) {
                    frame.draw_all(&bg, [widget.rect.x, widget.rect.y]);
                }
                if let Some(thumb) = thumbnails.item(guid).and_then(|i| i.thumbnail.as_ref()) {
                    let half = if thumb.width > CELL {
                        thumb.width / 2
                    } else {
                        thumb.width
                    };
                    let src_x = if (selected || hovered) && thumb.width > CELL {
                        half
                    } else {
                        0
                    };
                    let dx = (CELL as i32 - half as i32) / 2;
                    let dy = (CELL as i32 - thumb.height as i32) / 2;
                    frame.draw(
                        thumb,
                        Rect::new(src_x as i32, 0, half as i32, thumb.height as i32),
                        [widget.rect.x + dx, widget.rect.y + dy],
                    );
                } else if let Some(icon) = thumbnails.icon(art, guid) {
                    frame.draw_all(&icon, [widget.rect.x, widget.rect.y]);
                }
            }
        }
    }

    if let Some(card) = &layout.popup {
        if let Some(sheet) = art.image(dialog::BACKGROUND) {
            dialog::draw_nine_slice(frame, sheet, card.rect);
        } else {
            frame.fill(card.rect, [20, 32, 92]);
            let border = [120, 148, 212];
            frame.fill(
                Rect::new(card.rect.x, card.rect.y, card.rect.width, 2),
                border,
            );
            frame.fill(
                Rect::new(
                    card.rect.x,
                    card.rect.y + card.rect.height - 2,
                    card.rect.width,
                    2,
                ),
                border,
            );
            frame.fill(
                Rect::new(card.rect.x, card.rect.y, 2, card.rect.height),
                border,
            );
            frame.fill(
                Rect::new(
                    card.rect.x + card.rect.width - 2,
                    card.rect.y,
                    2,
                    card.rect.height,
                ),
                border,
            );
        }
        if let Some(icon) = thumbnails.icon(art, card.guid) {
            frame.draw_all(&icon, [card.rect.x + 12, card.rect.y + 12]);
        }
        let text_x = card.rect.x + 178;
        if let Some(font) = art.font(12) {
            let header = card_header(&card.name, card.price);
            font.draw(frame, &header, [text_x, card.rect.y + 12], [235, 240, 255]);
        }
        if let Some(font) = art.font(10) {
            let max_w = (card.rect.width - 190).max(40);
            let mut y = card.rect.y + 32;
            let line_step = font.line_height + 2;
            let desc_lines = if card.description.is_empty() {
                Vec::new()
            } else {
                font.wrap(&card.description, max_w)
            };
            let mut rating_lines = Vec::new();
            for rating in &card.ratings {
                rating_lines.extend(font.wrap(rating, max_w));
            }
            let bottom = card.rect.y + card.rect.height - 4;
            for line in &desc_lines {
                if y + font.line_height <= bottom {
                    font.draw(frame, line, [text_x, y], [210, 224, 248]);
                }
                y += line_step;
            }
            if !desc_lines.is_empty() && !rating_lines.is_empty() {
                y += 4;
            }
            for line in &rating_lines {
                if y + font.line_height <= bottom {
                    font.draw(frame, line, [text_x, y], [248, 232, 168]);
                }
                y += line_step;
            }
        }
    }

    // A category button's text shows over it while the pointer is on it
    // (0x506765 gives the buttons their STR# 150/200-207/210 text). Where
    // the original puts the tip is not measured: here it is centered
    // above the button, as the Family Bin's are.
    if let Some([px, py]) = pointer
        && let Some(widget) = layout.widgets.iter().rev().find(|w| {
            matches!(w.kind, BuyWidgetKind::Button { .. })
                && !w.label.is_empty()
                && w.rect.contains(px, py)
        })
    {
        crate::neighborhood::draw_tooltip(
            frame,
            art,
            &widget.label,
            [widget.rect.x + widget.rect.width / 2, widget.rect.y - 18],
        );
    }
}

fn commercial_cat_bmps(zone: BuyZone) -> &'static [i32; 5] {
    match zone {
        BuyZone::Downtown | BuyZone::Residential => &DOWNTOWN_CAT_BMPS,
        BuyZone::Vacation => &VACATION_CAT_BMPS,
        BuyZone::Community => &COMMUNITY_CAT_BMPS,
        BuyZone::StudioTown => &STUDIO_CAT_BMPS,
        BuyZone::MagicTown => &MAGIC_CAT_BMPS,
    }
}

fn commercial_back_bmps(zone: BuyZone) -> &'static [i32; 5] {
    match zone {
        BuyZone::Downtown | BuyZone::Residential => &BACK_DOWNTOWN_BMPS,
        BuyZone::Vacation => &BACK_VACATION_BMPS,
        BuyZone::Community => &BACK_COMMUNITY_BMPS,
        BuyZone::StudioTown => &BACK_STUDIO_BMPS,
        BuyZone::MagicTown => &BACK_MAGIC_BMPS,
    }
}

fn commercial_sub_bmps(zone: BuyZone) -> &'static [i32; 8] {
    match zone {
        BuyZone::Vacation => &VACATION_SUB_BMPS,
        BuyZone::Community => &COMMUNITY_SUB_BMPS,
        BuyZone::Downtown | BuyZone::StudioTown | BuyZone::MagicTown | BuyZone::Residential => {
            &DOWNTOWN_SUB_BMPS
        }
    }
}

/// Parses an object's `TTAB` chunk to determine its user restriction
/// (`0x45775c..0x457978`: adults/kids/dogs/cats/pets only) and group-activity
/// flag (`0x4579da`) for `GameData/UIText.iff STR# 160[14..=19]`.
fn read_ttab_usage(iff: &Iff, ttab_id: i16) -> (Option<UsageRestriction>, bool) {
    let Ok(id) = u16::try_from(ttab_id) else {
        return (None, false);
    };
    let Some(chunk) = iff.get(b"TTAB", id) else {
        return (None, false);
    };
    let Ok(table) = InteractionTable::parse(iff.data(chunk)) else {
        return (None, false);
    };
    let mut non_debug = 0usize;
    let mut adults_only = true;
    let mut kids_only = true;
    let mut dogs_only = true;
    let mut cats_only = true;
    let mut pets_only = true;
    let mut group_activity = false;
    for action in &table.interactions {
        let f = action.flags;
        // Bit 7 (0x80): debug interaction, skipped by `0x45775c..0x457a25`.
        if (f & (1 << 7)) != 0 {
            continue;
        }
        non_debug += 1;
        let no_kids = (f & (1 << 4)) != 0;
        let no_adults = (f & (1 << 6)) != 0;
        let dogs = (f & (1 << 9)) != 0;
        let cats = (f & (1 << 10)) != 0;
        if !no_kids || dogs || cats {
            adults_only = false;
        }
        if !no_adults || dogs || cats {
            kids_only = false;
        }
        if !no_adults || !no_kids || cats {
            dogs_only = false;
        }
        if !no_adults || !no_kids || dogs {
            cats_only = false;
        }
        if !no_adults || !no_kids {
            pets_only = false;
        }
        // 0x4579da -> 0x41f12c: `joining_index` references a target interaction
        // by its TTAB menu `string_index`, not its dense vector position.
        if action.joining_index >= 0
            && table
                .interactions
                .iter()
                .any(|other| other.string_index == action.joining_index as u32)
        {
            group_activity = true;
        }
    }
    if non_debug == 0 {
        return (None, false);
    }
    // Check `adults_only`, `kids_only`, then distinguish both-species `pets_only`
    // (`!(dogs_only ^ cats_only)`) from species-specific `dogs_only` / `cats_only`
    // so all three Unleashed pet restriction labels (`STR# 160[17..=19]`) remain reachable.
    let restriction = if adults_only {
        Some(UsageRestriction::AdultsOnly)
    } else if kids_only {
        Some(UsageRestriction::KidsOnly)
    } else if pets_only && !(dogs_only ^ cats_only) {
        Some(UsageRestriction::PetsOnly)
    } else if dogs_only {
        Some(UsageRestriction::DogsOnly)
    } else if cats_only {
        Some(UsageRestriction::CatsOnly)
    } else {
        None
    };
    (restriction, group_activity)
}

fn read_i16(data: &[u8], offset: usize) -> i16 {
    if offset + 2 > data.len() {
        return 0;
    }
    i16::from_le_bytes([data[offset], data[offset + 1]])
}

/// Catalog text, in the game's code page, as a string.
fn decode_text(bytes: &[u8]) -> String {
    sims_formats::strings::decode(bytes, US_ENGLISH)
}

/// Encodes a Unicode string to Windows-1252 bytes for `BuyCatalog::from_items`
/// so synthetic tests match native `0x430100` `memcmp` ordering on extended
/// characters such as `™` (`0x99`) vs `©` (`0xA9`).
fn cp1252_bytes(text: &str) -> Vec<u8> {
    const HIGH: [(char, u8); 27] = [
        ('\u{20AC}', 0x80),
        ('\u{201A}', 0x82),
        ('\u{0192}', 0x83),
        ('\u{201E}', 0x84),
        ('\u{2026}', 0x85),
        ('\u{2020}', 0x86),
        ('\u{2021}', 0x87),
        ('\u{02C6}', 0x88),
        ('\u{2030}', 0x89),
        ('\u{0160}', 0x8A),
        ('\u{2039}', 0x8B),
        ('\u{0152}', 0x8C),
        ('\u{017D}', 0x8E),
        ('\u{2018}', 0x91),
        ('\u{2019}', 0x92),
        ('\u{201C}', 0x93),
        ('\u{201D}', 0x94),
        ('\u{2022}', 0x95),
        ('\u{2013}', 0x96),
        ('\u{2014}', 0x97),
        ('\u{02DC}', 0x98),
        ('\u{2122}', 0x99),
        ('\u{0161}', 0x9A),
        ('\u{203A}', 0x9B),
        ('\u{0153}', 0x9C),
        ('\u{017E}', 0x9E),
        ('\u{0178}', 0x9F),
    ];
    let mut out = Vec::with_capacity(text.len());
    for ch in text.chars() {
        let code = ch as u32;
        if code <= 0x7F || (0xA0..=0xFF).contains(&code) {
            out.push(code as u8);
        } else if let Some(&(_, byte)) = HIGH.iter().find(|&&(c, _)| c == ch) {
            out.push(byte);
        } else {
            let mut buf = [0u8; 4];
            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::too_many_arguments)]
    fn make_item(
        guid: u32,
        price: i32,
        name: &str,
        description: &str,
        room_sort: u16,
        function_sort: u16,
        function_subsort: u16,
        ratings: [i16; 7],
        skill_flags: u16,
    ) -> BuyItem {
        BuyItem {
            guid,
            price,
            name: name.into(),
            description: description.into(),
            room_sort,
            function_sort,
            function_subsort,
            downtown_sort: 0,
            vacation_sort: 0,
            community_sort: 0,
            studio_sort: 0,
            magic_sort: 0,
            build_mode_type: 0,
            ratings,
            skill_flags,
            usage_restriction: None,
            group_activity: false,
        }
    }

    fn sample_catalog() -> BuyCatalog {
        BuyCatalog::from_items(vec![
            make_item(
                0x1111_1111,
                200,
                "Fancy Chair",
                "Comfy.",
                0x20, // Dining Room
                0x01, // Seating
                0x01, // Dining Chairs
                [0, 4, 0, 0, 0, 0, 1],
                0,
            ),
            make_item(
                0x26bf_bb29,
                80,
                "Werkbunnst All Purpose Chair",
                "Minimal.",
                0x20,
                0x01,
                0x01,
                [0, 2, 0, 0, 0, 0, 0],
                0,
            ),
            make_item(
                0x2222_2222,
                450,
                "Comfy Sofa",
                "Soft.",
                0x08, // Living Room
                0x01, // Seating
                0x04, // Sofas
                [0, 6, 0, 0, 3, 0, 2],
                0x04, // + Logic
            ),
        ])
    }

    #[test]
    fn the_sell_prompt_writes_its_refund_as_money() {
        // `0x50ced4`: the locale's currency formatter, as the Buy popup's
        // price and the panels write money.
        let labels = SellLabels {
            dispose: "gone: %".into(),
            sell: "sell % for $.\r\nok".into(),
            cannot_delete: "keep %".into(),
            build_dispose: "build-gone: %".into(),
            build_sell: "build-sell % for $.".into(),
            build_cannot_delete: "build-keep %".into(),
        };
        let info = |refund, can_delete, is_build_object| SellInfo {
            guid: 0,
            name: "Item".into(),
            refund,
            can_delete,
            is_build_object,
        };
        assert_eq!(
            labels.format(&info(6500, true, false)),
            ["sell Item for $6,500.", "ok"]
        );
        assert_eq!(
            labels.format(&info(250, true, false)),
            ["sell Item for $250.", "ok"]
        );
        assert_eq!(
            labels.format(&info(1_234_567, true, false))[0],
            "sell Item for $1,234,567."
        );
        assert_eq!(labels.format(&info(0, true, false)), ["gone: Item"]);
        // `0x50ce27` tests the refund against 0, so a negative value still
        // reads as a sale.
        assert!(labels.format(&info(-5, true, false))[0].starts_with("sell Item for "));
        assert_eq!(labels.format(&info(6500, false, false)), ["keep Item"]);
        // Build Mode items (`OBJD + 0x8a != 0`, `0x50cdf1`) use entries 3..=5.
        assert_eq!(
            labels.format(&info(320, true, true)),
            ["build-sell Item for $320."]
        );
        assert_eq!(labels.format(&info(0, true, true)), ["build-gone: Item"]);
        assert_eq!(labels.format(&info(320, false, true)), ["build-keep Item"]);
        // Empty object name falls back to `<Unknown>` (`0x50ce80`).
        assert_eq!(
            labels.format(&SellInfo {
                guid: 0,
                name: String::new(),
                refund: 0,
                can_delete: false,
                is_build_object: false,
            }),
            ["keep <Unknown>"]
        );
    }

    #[test]
    fn dispose_popup_layout_slide_and_fallback_window_rendering() {
        let labels = SellLabels::default();
        let info = SellInfo {
            guid: 0x1234,
            name: "Chair".into(),
            refund: 120,
            can_delete: true,
            is_build_object: false,
        };
        // Native `0x50a104..0x50a134`: x = 220 (`[0x6f3640] = 0xdc`), y = 500,
        // width = 580, height = 100 at 800×600.
        let prompt = layout_dispose_popup([800, 600], &labels, &info);
        assert_eq!(prompt.rect, Rect::new(DISPOSE_POPUP_X, 500, 580, STRIP));

        // Slide interpolator: clock_us == 0 snaps immediately; live clock slides
        // monotonically from `STRIP` (100) down to 0 over `DISPOSE_SLIDE_DURATION_US`.
        let mut slide = DisposeSlideState::default();
        assert_eq!(slide.offset_y(true, 0, STRIP), 0);
        // Advancing from clock_us == 0 to 1 µs must stay snapped at 0 (no jump out of view).
        assert_eq!(slide.offset_y(true, 1, STRIP), 0);
        assert!(!slide.is_animating(1));
        slide.reset();
        assert_eq!(slide.offset_y(true, 1_000_000, STRIP), STRIP);
        let mid = slide.offset_y(true, 1_000_000 + DISPOSE_SLIDE_DURATION_US / 2, STRIP);
        assert!((45..=55).contains(&mid), "mid slide offset={mid}");
        assert_eq!(
            slide.offset_y(true, 1_000_000 + DISPOSE_SLIDE_DURATION_US, STRIP),
            0
        );
        assert_eq!(slide.offset_y(false, 2_000_000, STRIP), 0);

        // Fallback window rendering without UIGraphics art fills the popup rect
        // and respects slide clipping (`slide_offset_y = 60` leaves y=500..559 untouched).
        let art = Art::default();
        let thumbs = Thumbnails::default();
        let mut frame = Frame::new(800, 600, [0, 0, 0]);
        draw_dispose_popup(&mut frame, &art, &thumbs, &prompt, 60);
        assert_eq!(frame.pixel(250, 510), Some([0, 0, 0]));
        assert_eq!(frame.pixel(250, 560), Some([120, 148, 212]));
        assert_eq!(frame.pixel(250, 575), Some([20, 32, 92]));
        // Left cluster x < 220 is untouched.
        assert_eq!(frame.pixel(219, 575), Some([0, 0, 0]));
    }

    #[test]
    fn the_popup_writes_its_price_as_money() {
        assert_eq!(card_header("Item", 80), "Item    $80");
        assert_eq!(card_header("Item B", 6_500), "Item B    $6,500");
        assert_eq!(card_header("Item C", 1_234_567), "Item C    $1,234,567");
    }

    #[test]
    fn buy_catalog_sorts_by_price_and_filters_subcategories() {
        let cat = sample_catalog();
        let mut state = BuyState::default();
        assert!(state.apply(&Command::BuyCategory(0))); // Seating -> Dining Chairs (sub 0)
        let dining: Vec<u32> = cat.filtered(&state).iter().map(|i| i.guid).collect();
        assert_eq!(dining, [0x26bf_bb29, 0x1111_1111]);

        assert!(state.apply(&Command::BuySubcategory(2))); // Sofas
        let sofas: Vec<u32> = cat.filtered(&state).iter().map(|i| i.guid).collect();
        assert_eq!(sofas, [0x2222_2222]);

        assert!(state.apply(&Command::BuySubcategory(7))); // All Seating (0xff)
        let all: Vec<u32> = cat.filtered(&state).iter().map(|i| i.guid).collect();
        assert_eq!(all, [0x26bf_bb29, 0x1111_1111, 0x2222_2222]);

        // Equal-price items compare raw Windows-1252 CTSS bytes (`0x4cd9a5`
        // -> `0x430100` -> `memcmp` at `0x6363e0`), so `Zoo` precedes `apple`
        // and `™` (`0x99`) precedes `©` (`0xA9`).
        let tied = BuyCatalog::from_items(vec![
            make_item(1, 100, "apple", "", 1, 1, 1, [0; 7], 0),
            make_item(2, 100, "Zoo", "", 1, 1, 1, [0; 7], 0),
            make_item(3, 100, "Lamp©", "", 1, 1, 1, [0; 7], 0),
            make_item(4, 100, "Lamp™", "", 1, 1, 1, [0; 7], 0),
        ]);
        let names: Vec<&str> = tied.all().iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Lamp™", "Lamp©", "Zoo", "apple"]);
    }

    #[test]
    fn buy_layout_hits_recorded_seating_and_first_slot_coords() {
        let cat = sample_catalog();
        let art = Art::default();
        let mut state = BuyState::default();
        let top = layout([800, 600], &cat, &state, &art, 2542);
        // Recorded click (258, 524) hits Seating (category 0).
        assert_eq!(top.press([258, 524]), Some(Command::BuyCategory(0)));

        state.apply(&Command::BuyCategory(0));
        let seating = layout([800, 600], &cat, &state, &art, 2542);
        // Recorded click (437, 523) hits slot 0 (Werkbunnst Chair, $80).
        assert_eq!(
            seating.press([437, 523]),
            Some(Command::BuyItem(0x26bf_bb29))
        );
        // Selecting an item populates formatted ratings on the popup card.
        state.selected = Some(0x2222_2222);
        let with_popup = layout([800, 600], &cat, &state, &art, 2542);
        let popup = with_popup.popup.expect("popup card for selected item");
        assert_eq!(
            popup.ratings,
            vec!["Comfort: 6", "Energy: 3", "Room: 2", "+ Logic"]
        );
        // Second Buy click toggles sort between ByFunction and ByRoom and
        // returns to top-level categories.
        assert!(state.apply(&Command::BuyToggleSort));
        assert_eq!(state.sort, BuySort::ByRoom);
        assert_eq!(state.category, None);
        assert_eq!(state.selected, None);
        assert!(state.apply(&Command::BuyToggleSort));
        assert_eq!(state.sort, BuySort::ByFunction);
    }

    /// A synthetic `UIText.iff` whose category tables (STR# 150, 200–207
    /// and 210) hold `T<id>.<n>` in US English.
    fn category_labels() -> BuyLabels {
        let mut tables = vec![(150u16, 56usize), (210, 5)];
        tables.extend((200..=207).map(|id| (id, 4)));
        let payloads: Vec<(u16, Vec<u8>)> = tables
            .into_iter()
            .map(|(id, count)| {
                let mut bytes = (-3i16).to_le_bytes().to_vec();
                bytes.extend((count as u16).to_le_bytes());
                for n in 1..=count {
                    bytes.push(1);
                    bytes.extend(format!("T{id}.{n}").into_bytes());
                    bytes.extend([0, 0]);
                }
                (id, bytes)
            })
            .collect();
        let chunks: Vec<(&[u8; 4], u16, &[u8])> = payloads
            .iter()
            .map(|(id, bytes)| (b"STR#", *id, bytes.as_slice()))
            .collect();
        let mut file = build_iff(&chunks);
        // Mark each chunk little-endian (flag 0x10), as UIText.iff's are.
        let mut at = 64;
        while at + 76 <= file.len() {
            let size = u32::from_be_bytes(file[at + 4..at + 8].try_into().unwrap()) as usize;
            file[at + 10..at + 12].copy_from_slice(&0x10u16.to_be_bytes());
            at += size;
        }
        let iff = Iff::parse(file).expect("synthetic UIText.iff");
        BuyLabels::from_iff(&iff, 1).expect("category tables")
    }

    fn button_labels(layout: &BuyLayout) -> Vec<(Command, String)> {
        layout
            .widgets
            .iter()
            .filter(|w| matches!(w.kind, BuyWidgetKind::Button { .. }))
            .filter_map(|w| Some((w.command.clone()?, w.label.clone())))
            .collect()
    }

    #[test]
    fn category_buttons_carry_their_buy_labels() {
        let cat = sample_catalog().with_category_labels(category_labels());
        let art = Art::default();
        let mut state = BuyState::default();

        // Residential by function: STR# 150 row 1 (strings 9 to 16).
        let top = layout([800, 600], &cat, &state, &art, 0);
        let labels = button_labels(&top);
        assert_eq!(labels.len(), 8);
        for (i, (command, label)) in labels.iter().enumerate() {
            assert_eq!(*command, Command::BuyCategory(i));
            assert_eq!(*label, format!("T150.{}", 9 + i));
        }

        // Inside Seating: function row 0 (STR# 200) for slots 0 to 3, then
        // STR# 210's 4, 5, 2 and 3 for slots 4 to 7; Seating shows no 4/5.
        state.apply(&Command::BuyCategory(0));
        let seating = button_labels(&layout([800, 600], &cat, &state, &art, 0));
        let sub = |n: usize| {
            seating
                .iter()
                .find(|(c, _)| *c == Command::BuySubcategory(n))
                .map(|(_, l)| l.clone())
        };
        assert_eq!(sub(0).as_deref(), Some("T200.1"));
        assert_eq!(sub(3).as_deref(), Some("T200.4"));
        assert_eq!(sub(4), None);
        assert_eq!(sub(6).as_deref(), Some("T210.2"));
        assert_eq!(sub(7).as_deref(), Some("T210.3"));
        assert!(
            seating
                .iter()
                .any(|(c, l)| *c == Command::BuyBack && l.is_empty()),
            "the back button has no category label"
        );

        // Miscellaneous (category 7) reads STR# 207 and shows Pets/Magic.
        state.apply(&Command::BuyCategory(7));
        let misc = button_labels(&layout([800, 600], &cat, &state, &art, 0));
        let label_of = |n: usize| {
            misc.iter()
                .find(|(c, _)| *c == Command::BuySubcategory(n))
                .map(|(_, l)| l.clone())
        };
        assert_eq!(label_of(0).as_deref(), Some("T207.1"));
        assert_eq!(label_of(4).as_deref(), Some("T210.4"));
        assert_eq!(label_of(5).as_deref(), Some("T210.5"));

        // Residential by room: STR# 150 row 0; its subcategories are the
        // functions, row 1.
        state.apply(&Command::BuyBack);
        state.apply(&Command::BuyToggleSort);
        let rooms = button_labels(&layout([800, 600], &cat, &state, &art, 0));
        assert_eq!(rooms[0].1, "T150.1");
        assert_eq!(rooms[7].1, "T150.8");
        state.apply(&Command::BuyCategory(2));
        let bedroom = button_labels(&layout([800, 600], &cat, &state, &art, 0));
        assert!(
            bedroom
                .iter()
                .any(|(c, l)| *c == Command::BuySubcategory(2) && l == "T150.11")
        );
    }

    #[test]
    fn commercial_roots_hide_columns_four_to_six() {
        let cat = sample_catalog().with_category_labels(category_labels());
        let art = Art::default();
        for (zone, catalog) in [
            (BuyZone::Downtown, 2),
            (BuyZone::Vacation, 3),
            (BuyZone::Community, 4),
            (BuyZone::StudioTown, 5),
        ] {
            assert_eq!(zone.catalog(BuySort::ByFunction), catalog);
            assert_eq!(zone.root_columns(), vec![0, 1, 2, 3, 7]);
            let mut state = BuyState::default();
            state.set_zone(zone);
            let labels = button_labels(&layout([800, 600], &cat, &state, &art, 0));
            let expected: Vec<String> = [0, 1, 2, 3, 7]
                .iter()
                .map(|c| format!("T150.{}", catalog * 8 + c + 1))
                .collect();
            assert_eq!(
                labels.iter().map(|(_, l)| l.clone()).collect::<Vec<_>>(),
                expected,
                "{zone:?}"
            );
            // A column's label matches its category's sort bit.
            for (i, column) in zone.root_columns().into_iter().enumerate() {
                assert_eq!(COMMERCIAL_BITS[i], 1 << column);
            }
        }
        // Magic Town reads row 5, with buttons 2 and 3 from row 5 column 4
        // and row 4 column 2.
        let mut state = BuyState::default();
        state.set_zone(BuyZone::MagicTown);
        assert_eq!(state.zone.catalog(state.sort), 6);
        let magic: Vec<String> = button_labels(&layout([800, 600], &cat, &state, &art, 0))
            .into_iter()
            .map(|(_, l)| l)
            .collect();
        assert_eq!(
            magic,
            ["T150.41", "T150.42", "T150.45", "T150.35", "T150.48"]
        );
        // Inside a commercial category the subcategories are the functions.
        state.apply(&Command::BuyCategory(1));
        let sub = button_labels(&layout([800, 600], &cat, &state, &art, 0));
        assert!(
            sub.iter()
                .any(|(c, l)| *c == Command::BuySubcategory(7) && l == "T150.16")
        );
    }

    #[test]
    fn category_labels_are_empty_without_buy_labels_and_draw_safely() {
        let cat = sample_catalog();
        let art = Art::default();
        let state = BuyState::default();
        let top = layout([800, 600], &cat, &state, &art, 0);
        assert!(top.widgets.iter().all(|w| w.label.is_empty()));
        let labelled = sample_catalog().with_category_labels(category_labels());
        let top = layout([800, 600], &labelled, &state, &art, 0);
        let first = top.widgets[0].rect;
        let mut frame = Frame::new(800, 600, [0, 0, 0]);
        draw(
            &mut frame,
            &art,
            &Thumbnails::default(),
            &top,
            Some([first.x + 1, first.y + 1]),
        );
    }

    /// Builds a minimal IFF 2.5 buffer from `(type_code, id, payload)` chunks.
    fn build_iff(chunks: &[(&[u8; 4], u16, &[u8])]) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"IFF FILE 2.5:TYPE FOLLOWED BY SIZE\0 JAMIE DOORNBOS & MAXIS 1");
        buf.resize(64, 0);
        for &(tag, id, payload) in chunks {
            let size = (76 + payload.len()) as u32;
            buf.extend_from_slice(tag);
            buf.extend_from_slice(&size.to_be_bytes());
            buf.extend_from_slice(&id.to_be_bytes());
            buf.extend_from_slice(&0u16.to_be_bytes()); // flags
            buf.extend_from_slice(&[0u8; 64]); // label
            buf.extend_from_slice(payload);
        }
        buf
    }

    #[test]
    fn function_only_residential_item_is_left_out_of_by_function() {
        // The fill loop (`0x5077bb..0x5079b2`) checks the room word
        // (`0x4cb905` at `0x5078a3`) before the function subsort
        // (`0x4cb93b`), so an object with `room_sort == 0` is not listed
        // by function even though its function bits match.
        let function_only = make_item(0x3333_3333, 150, "Item A", "", 0, 0x01, 0x01, [0; 7], 0);
        let roomed = make_item(0x4444_4444, 160, "Item B", "", 0x08, 0x01, 0x01, [0; 7], 0);
        let cat = BuyCatalog::from_items(vec![function_only, roomed]);
        // Zone membership is unchanged.
        assert_eq!(cat.items_for_zone(BuyZone::Residential).len(), 2);
        let mut state = BuyState::default();
        assert!(state.apply(&Command::BuyCategory(0)));
        let shown: Vec<u32> = cat.filtered(&state).iter().map(|i| i.guid).collect();
        assert_eq!(shown, [0x4444_4444]);
        assert!(state.apply(&Command::BuySubcategory(7))); // 0xff: every subsort
        let shown: Vec<u32> = cat.filtered(&state).iter().map(|i| i.guid).collect();
        assert_eq!(shown, [0x4444_4444]);
    }

    #[test]
    fn commercial_subcategory_seven_needs_a_function_bit() {
        // `0x4cb91d` at `0x5078f4`: commercial subcategory 7 lists only
        // objects whose function word has bit 0x40; a zero function word
        // is not a fallback.
        let mut no_function = make_item(1, 10, "Item A", "", 0, 0, 0, [0; 7], 0);
        let mut misc = make_item(2, 20, "Item B", "", 0, 0x40, 0, [0; 7], 0);
        for item in [&mut no_function, &mut misc] {
            item.downtown_sort = 0x01;
            item.vacation_sort = 0x01;
            item.community_sort = 0x01;
            item.studio_sort = 0x01;
            item.magic_sort = 0x01;
        }
        let cat = BuyCatalog::from_items(vec![no_function, misc]);
        for zone in [
            BuyZone::Downtown,
            BuyZone::Vacation,
            BuyZone::Community,
            BuyZone::StudioTown,
            BuyZone::MagicTown,
        ] {
            let mut state = BuyState::default();
            state.set_zone(zone);
            state.apply(&Command::BuyCategory(0));
            state.apply(&Command::BuySubcategory(7));
            let shown: Vec<u32> = cat.filtered(&state).iter().map(|i| i.guid).collect();
            assert_eq!(shown, [2], "{zone:?}");
        }
    }

    #[test]
    fn reselecting_the_current_subcategory_does_nothing() {
        // `0x4cf4c4`/`0x4cf547`/`0x4cf6aa` return early when unchanged.
        let mut state = BuyState::default();
        state.apply(&Command::BuyCategory(0));
        state.apply(&Command::BuySubcategory(2));
        state.apply(&Command::BuyPage(1));
        state.selected = Some(7);
        let before = state;
        assert!(!state.apply(&Command::BuySubcategory(2)));
        assert_eq!(state, before);
        assert_eq!(state.page, 1);
    }

    #[test]
    fn category_pages_are_remembered_across_back_and_buy_entry() {
        let mut state = BuyState::default();
        state.apply(&Command::BuyCategory(0));
        assert!(state.apply(&Command::BuyPage(1)));
        assert!(state.apply(&Command::BuyPage(1)));
        assert_eq!(state.page, 2);
        // `0x4cf3c8(0)`: Back shows page 0 and saves nothing.
        assert!(state.apply(&Command::BuyBack));
        assert_eq!(state.page, 0);
        // `0x4cf83f` stored the page each change left, so the second page
        // turn remembered page 1.
        assert!(state.apply(&Command::BuyCategory(0)));
        assert_eq!(state.page, 1);

        // Entering Buy Mode again (`0x4cebfc`) keeps the memory.
        state.reset();
        assert_eq!(state.category, None);
        assert_eq!(state.page, 0);
        state.apply(&Command::BuyCategory(0));
        assert_eq!(state.page, 1);

        // Subcategories: the old one's page is saved and the new one's
        // loaded (`0x4cf3da`, `0x4cf47a`).
        state.apply(&Command::BuyPage(2)); // saves 1 under (0, 0), shows 3
        state.apply(&Command::BuySubcategory(3)); // saves 3 under (0, 0)
        assert_eq!(state.page, 0);
        state.apply(&Command::BuyPage(1)); // saves 0 under (0, 3)
        state.apply(&Command::BuySubcategory(0)); // saves 1 under (0, 3)
        assert_eq!(state.page, 3);
        state.apply(&Command::BuySubcategory(3));
        assert_eq!(state.page, 1);

        // A category press forces subcategory 0 and shows its page; the
        // memory is shared by every sort.
        state.apply(&Command::BuyBack);
        state.apply(&Command::BuyToggleSort);
        assert_eq!(state.sort, BuySort::ByRoom);
        state.apply(&Command::BuyCategory(0));
        assert_eq!((state.subcategory, state.page), (0, 3));
        state.apply(&Command::BuyCategory(1));
        assert_eq!((state.subcategory, state.page), (0, 0));

        // `0x4cfe1c` forgets everything.
        state.clear_page_memory();
        state.apply(&Command::BuyCategory(0));
        assert_eq!(state.page, 0);
    }

    #[test]
    fn buy_button_toggles_sort_only_on_residential_and_downtown_lots() {
        // `0x53a4c2..0x53a4e0`: catalog modes 3 to 6 skip `0x4cf3af`.
        assert!(BuyState::buy_button_toggles_sort(BuyZone::Residential));
        assert!(BuyState::buy_button_toggles_sort(BuyZone::Downtown));
        for zone in [
            BuyZone::Vacation,
            BuyZone::Community,
            BuyZone::StudioTown,
            BuyZone::MagicTown,
        ] {
            assert!(!BuyState::buy_button_toggles_sort(zone), "{zone:?}");
        }
    }

    #[test]
    fn unzoned_lots_get_the_residential_catalog() {
        // `0x42b9e3` returns 0 → `0x40747c` false → `0x4cebf4`.
        for lot in [1, 58, 60, 68, 69] {
            assert_eq!(BuyZone::for_lot(lot, None), BuyZone::Residential, "{lot}");
            assert_eq!(BuyZone::for_lot(lot, Some(1)), BuyZone::Residential);
            assert_eq!(BuyZone::for_lot(lot, Some(2)), BuyZone::Community);
        }
        assert_eq!(BuyZone::for_lot(25, None), BuyZone::Downtown);
        assert_eq!(BuyZone::for_lot(42, None), BuyZone::Vacation);
        assert_eq!(BuyZone::for_lot(85, None), BuyZone::StudioTown);
        assert_eq!(BuyZone::for_lot(95, None), BuyZone::MagicTown);
    }

    /// Encodes a minimal TTAB v7 chunk from `(string_index, flags, joining_index)` tuples.
    fn build_ttab(rows: &[(u32, u32, i32)]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(rows.len() as u16).to_le_bytes());
        out.extend_from_slice(&7u16.to_le_bytes()); // version 7 (no compression flag)
        for &(string_index, flags, joining_index) in rows {
            out.extend_from_slice(&4096u16.to_le_bytes()); // action
            out.extend_from_slice(&0u16.to_le_bytes()); // test
            out.extend_from_slice(&0u32.to_le_bytes()); // motive count
            out.extend_from_slice(&flags.to_le_bytes());
            out.extend_from_slice(&string_index.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // attenuation_code
            out.extend_from_slice(&0f32.to_le_bytes()); // attenuation
            out.extend_from_slice(&50u32.to_le_bytes()); // autonomy
            out.extend_from_slice(&joining_index.to_le_bytes());
        }
        out
    }

    #[test]
    fn ttab_usage_matches_191_sparse_joining_id_and_pets_precedence() {
        // Sparse menu string IDs: `joining_index = 42` matches `string_index == 42`
        // even though `interactions.len() == 2` (`0x41f12c`).
        let sparse_ttab = build_ttab(&[(10, 0, 42), (42, 0, -1)]);
        let iff = Iff::parse(build_iff(&[(b"TTAB", 128, &sparse_ttab)])).unwrap();
        assert_eq!(read_ttab_usage(&iff, 128), (None, true));

        // Nonexistent low `joining_index = 0` must NOT match when no interaction
        // has `string_index == 0` (even though `0 < interactions.len()`).
        let bogus_join = build_ttab(&[(10, 0, 0), (20, 0, -1)]);
        let iff_bogus = Iff::parse(build_iff(&[(b"TTAB", 128, &bogus_join)])).unwrap();
        assert_eq!(read_ttab_usage(&iff_bogus, 128), (None, false));

        // Pet restriction labels (`STR# 160[17..=19]`): dog-only, cat-only, and
        // both-species Pets Only must all be reachable without shadowing each other.
        let pet_flags = (1 << 4) | (1 << 6);
        let dog_ttab = build_ttab(&[(1, pet_flags | (1 << 9), -1)]);
        let iff_dog = Iff::parse(build_iff(&[(b"TTAB", 128, &dog_ttab)])).unwrap();
        assert_eq!(
            read_ttab_usage(&iff_dog, 128),
            (Some(UsageRestriction::DogsOnly), false)
        );
        let cat_ttab = build_ttab(&[(1, pet_flags | (1 << 10), -1)]);
        let iff_cat = Iff::parse(build_iff(&[(b"TTAB", 128, &cat_ttab)])).unwrap();
        assert_eq!(
            read_ttab_usage(&iff_cat, 128),
            (Some(UsageRestriction::CatsOnly), false)
        );
        let both_pets_ttab = build_ttab(&[(1, pet_flags | (1 << 9) | (1 << 10), -1)]);
        let iff_pets = Iff::parse(build_iff(&[(b"TTAB", 128, &both_pets_ttab)])).unwrap();
        assert_eq!(
            read_ttab_usage(&iff_pets, 128),
            (Some(UsageRestriction::PetsOnly), false)
        );
    }
}
