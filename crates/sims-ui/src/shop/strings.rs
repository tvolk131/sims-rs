//! [`ShopStrings`]: the pickers' localized labels and their fallbacks.

use super::{
    CHARM_STR, CLOTHING_STR, ChoiceDialog, DIALOG_LABELS_STR, PET_STR, ShopKind, WardrobeCategory,
};
use crate::{Error, Result};
use sims_content::Install;
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;

/// Localized labels read from `GameData/UIText.iff` (`STR#` 142, 220, 221) with
/// generic technical fallbacks when an install is not present.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShopStrings {
    /// The choice dialogs' accept button: standard label 3 (`0x5e5214`,
    /// "OK", `STR# 142` entry 0).
    pub ok: String,
    pub buy_clothing: String,
    pub buy_pet: String,
    pub buy_generic: String,
    pub try_on: String,
    /// The list pickers' and the clothing choice dialog's Cancel: `STR#
    /// 220` entry 3, or `STR# 142` entry 1 without it.
    pub cancel: String,
    /// The pet choice dialog's Cancel, `STR# 221` entry 3 (`+0x114`).
    pub cancel_pet: String,
    /// The Charm's Cancel, `STR# 273` entry 3 (`+0x118`).
    pub cancel_charm: String,
    pub prev_clothing: String,
    pub next_clothing: String,
    pub prev_pet: String,
    pub next_pet: String,
    pub title_wardrobe: String,
    pub title_pajamas: String,
    pub title_swimwear: String,
    pub title_formalwear: String,
    pub title_winterwear: String,
    pub title_vacation: String,
    pub title_pet: String,
    /// The Charm's title, `STR# 273[4]` ("Choose the New You").
    pub title_charm: String,
    pub title_studio: String,
    pub title_magic: String,
}

impl Default for ShopStrings {
    fn default() -> Self {
        Self {
            ok: "OK".into(),
            buy_clothing: "Buy".into(),
            buy_pet: "Adopt".into(),
            buy_generic: "Buy".into(),
            try_on: "Try On".into(),
            cancel: "Cancel".into(),
            cancel_pet: "Cancel".into(),
            cancel_charm: "Cancel".into(),
            prev_clothing: "Prev".into(),
            next_clothing: "Next".into(),
            prev_pet: "Prev".into(),
            next_pet: "Next".into(),
            title_wardrobe: "Wardrobe".into(),
            title_pajamas: "Sleepwear".into(),
            title_swimwear: "Swimwear".into(),
            title_formalwear: "Formalwear".into(),
            title_winterwear: "Winterwear".into(),
            title_vacation: "Vacation Kiosk".into(),
            title_pet: "Pet Adoption".into(),
            title_charm: "Choose the New You".into(),
            title_studio: "Studio Wardrobe".into(),
            title_magic: "Magic Vendor".into(),
        }
    }
}

impl ShopStrings {
    /// Loads localized shop, wardrobe, and pet adoption labels from
    /// `GameData/UIText.iff` for `language` (1 = US English).
    pub fn load(install: &Install, language: u8) -> Result<Self> {
        let path = install
            .file("GameData/UIText.iff")
            .map_err(Error::Content)?;
        let bytes = std::fs::read(&path).map_err(Error::Io)?;
        let iff = Iff::parse(bytes).map_err(Error::Format)?;
        let mut strings = Self::default();

        let read_entry = |table: &StringTable, index: usize| -> Option<String> {
            table
                .get(index, language)
                .or_else(|| table.get(index, 1))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };

        if let Some(chunk) = iff.get(b"STR#", DIALOG_LABELS_STR)
            && let Ok(table) = StringTable::parse(iff.data(chunk))
        {
            if let Some(ok) = read_entry(&table, 0) {
                strings.ok = ok;
            }
            if let Some(cancel) = read_entry(&table, 1) {
                strings.cancel_pet.clone_from(&cancel);
                strings.cancel_charm.clone_from(&cancel);
                strings.cancel = cancel;
            }
        }

        if let Some(chunk) = iff.get(b"STR#", CLOTHING_STR)
            && let Ok(table) = StringTable::parse(iff.data(chunk))
        {
            if let Some(s) = read_entry(&table, 0) {
                strings.next_clothing = s;
            }
            if let Some(s) = read_entry(&table, 1) {
                strings.prev_clothing = s;
            }
            if let Some(s) = read_entry(&table, 2) {
                strings.buy_clothing = s;
            }
            if let Some(s) = read_entry(&table, 3) {
                strings.cancel = s;
            }
            if let Some(s) = read_entry(&table, 4) {
                strings.title_wardrobe = s;
            }
            if let Some(s) = read_entry(&table, 5) {
                strings.title_pajamas = s;
            }
            if let Some(s) = read_entry(&table, 6) {
                strings.title_swimwear = s;
            }
            if let Some(s) = read_entry(&table, 7) {
                strings.title_formalwear = s;
            }
        }

        if let Some(chunk) = iff.get(b"STR#", PET_STR)
            && let Ok(table) = StringTable::parse(iff.data(chunk))
        {
            if let Some(s) = read_entry(&table, 0) {
                strings.next_pet = s;
            }
            if let Some(s) = read_entry(&table, 1) {
                strings.prev_pet = s;
            }
            if let Some(s) = read_entry(&table, 2) {
                strings.buy_pet = s;
            }
            if let Some(s) = read_entry(&table, 3) {
                strings.cancel_pet = s;
            }
            if let Some(s) = read_entry(&table, 4) {
                strings.title_pet = s;
            }
        }

        // `cWinCharmDlg` reads entries 0 to 4 into `+0xf4..+0x124`
        // (`0x536c49..0x536cd5`), the title last, as the clothing dialog
        // does with `STR# 220`.
        if let Some(chunk) = iff.get(b"STR#", CHARM_STR)
            && let Ok(table) = StringTable::parse(iff.data(chunk))
        {
            if let Some(s) = read_entry(&table, 3) {
                strings.cancel_charm = s;
            }
            if let Some(s) = read_entry(&table, 4) {
                strings.title_charm = s;
            }
        }

        Ok(strings)
    }

    /// Returns the localized dialog title for `kind`.
    pub fn title_for(&self, kind: ShopKind) -> &str {
        match kind {
            ShopKind::DowntownBoutique(WardrobeCategory::Formal) => &self.title_formalwear,
            ShopKind::DowntownBoutique(WardrobeCategory::Swimwear) => &self.title_swimwear,
            ShopKind::DowntownBoutique(WardrobeCategory::Pajamas) => &self.title_pajamas,
            ShopKind::DowntownBoutique(WardrobeCategory::Winterwear) => &self.title_winterwear,
            ShopKind::DowntownBoutique(WardrobeCategory::Everyday) => &self.title_wardrobe,
            ShopKind::VacationKiosk => &self.title_vacation,
            ShopKind::PetAdoption => &self.title_pet,
            ShopKind::StudioWardrobe => &self.title_studio,
            ShopKind::MagicVendor => &self.title_magic,
        }
    }

    /// The title of a choice dialog: entry 4 of its table, whatever the
    /// wardrobe mode (`0x50914a` reads entries 0 to 4 only).
    pub fn choice_title(&self, choice: ChoiceDialog) -> &str {
        match choice {
            ChoiceDialog::Clothing => &self.title_wardrobe,
            ChoiceDialog::Charm => &self.title_charm,
            ChoiceDialog::Pet => &self.title_pet,
        }
    }

    /// The Cancel of a choice dialog: entry 3 of its table (`0x5092f2`,
    /// the charm's `0x536df1`, the pet's `0x521afc`).
    pub fn choice_cancel(&self, choice: ChoiceDialog) -> &str {
        match choice {
            ChoiceDialog::Clothing => &self.cancel,
            ChoiceDialog::Charm => &self.cancel_charm,
            ChoiceDialog::Pet => &self.cancel_pet,
        }
    }

    /// Returns the localized Buy / Adopt button label for `kind`.
    pub fn buy_label_for(&self, kind: ShopKind) -> &str {
        match kind {
            ShopKind::DowntownBoutique(_) | ShopKind::StudioWardrobe => &self.buy_clothing,
            ShopKind::PetAdoption => &self.buy_pet,
            ShopKind::VacationKiosk | ShopKind::MagicVendor => &self.buy_generic,
        }
    }
}
