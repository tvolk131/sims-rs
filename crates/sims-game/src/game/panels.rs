//! Special panels' cancel answers, the default shop items, panel modes, and the tutorial marker.

use super::*;

pub(super) fn special_panel_cancel_response(request: &SpecialPanelRequest) -> SpecialPanelResponse {
    match request {
        SpecialPanelRequest::DowntownLotPicker
        | SpecialPanelRequest::VacationLotPicker { .. }
        | SpecialPanelRequest::OldTownLotPicker { .. }
        | SpecialPanelRequest::StudioTownLotPicker { .. }
        | SpecialPanelRequest::MagicTownLotPicker { .. } => SpecialPanelResponse::Lot(None),
        SpecialPanelRequest::CallNeighbor { .. } => SpecialPanelResponse::Neighbor(None),
        SpecialPanelRequest::WardrobeShop { .. }
        | SpecialPanelRequest::PetPicker { .. }
        | SpecialPanelRequest::CharmTransform { .. } => SpecialPanelResponse::Selection {
            accepted: false,
            index: 0,
        },
        SpecialPanelRequest::SpellBook { .. } | SpecialPanelRequest::CookBook { .. } => {
            SpecialPanelResponse::Dismissed
        }
    }
}

pub(super) fn build_default_shop_items(
    kind: ShopKind,
    purchased: &BTreeSet<String>,
) -> Vec<ShopItem> {
    let make = |id: &str,
                name: &str,
                desc: &str,
                price: i32,
                currency: CurrencyKind,
                supports_try_on: bool| ShopItem {
        id: id.to_owned(),
        name: name.to_owned(),
        description: desc.to_owned(),
        price,
        currency,
        icon: None,
        supports_try_on,
        owned: purchased.contains(id),
        available: true,
    };
    match kind {
        ShopKind::DowntownBoutique(WardrobeCategory::Formal) => vec![
            make(
                "dt_formal_1",
                "Evening Suit",
                "Formal outfit",
                250,
                CurrencyKind::Simoleons,
                true,
            ),
            make(
                "dt_formal_2",
                "Gala Gown",
                "Formal outfit",
                350,
                CurrencyKind::Simoleons,
                true,
            ),
            make(
                "dt_formal_3",
                "Classic Tuxedo",
                "Formal outfit",
                425,
                CurrencyKind::Simoleons,
                true,
            ),
        ],
        ShopKind::DowntownBoutique(WardrobeCategory::Swimwear) => vec![
            make(
                "dt_swim_1",
                "Poolside Swimsuit",
                "Swimwear",
                120,
                CurrencyKind::Simoleons,
                true,
            ),
            make(
                "dt_swim_2",
                "Resort Trunks",
                "Swimwear",
                150,
                CurrencyKind::Simoleons,
                true,
            ),
        ],
        ShopKind::DowntownBoutique(WardrobeCategory::Pajamas) => vec![
            make(
                "dt_pj_1",
                "Silk Sleepwear",
                "Pajamas",
                140,
                CurrencyKind::Simoleons,
                true,
            ),
            make(
                "dt_pj_2",
                "Lounge Set",
                "Pajamas",
                180,
                CurrencyKind::Simoleons,
                true,
            ),
        ],
        ShopKind::DowntownBoutique(WardrobeCategory::Winterwear) => vec![
            make(
                "dt_winter_1",
                "Alpine Parka",
                "Winterwear",
                220,
                CurrencyKind::Simoleons,
                true,
            ),
            make(
                "dt_winter_2",
                "Wool Overcoat",
                "Winterwear",
                275,
                CurrencyKind::Simoleons,
                true,
            ),
        ],
        ShopKind::DowntownBoutique(WardrobeCategory::Everyday) => vec![
            make(
                "dt_day_1",
                "Casual Ensemble",
                "Everyday outfit",
                160,
                CurrencyKind::Simoleons,
                true,
            ),
            make(
                "dt_day_2",
                "City Jacket",
                "Everyday outfit",
                210,
                CurrencyKind::Simoleons,
                true,
            ),
        ],
        ShopKind::VacationKiosk => vec![
            make(
                "vac_souvenir_1",
                "Island Tiki",
                "Vacation souvenir",
                75,
                CurrencyKind::Simoleons,
                false,
            ),
            make(
                "vac_souvenir_2",
                "Snow Globe",
                "Vacation souvenir",
                95,
                CurrencyKind::Simoleons,
                false,
            ),
            make(
                "vac_rental_1",
                "Volleyball Set",
                "Resort rental",
                125,
                CurrencyKind::Simoleons,
                false,
            ),
        ],
        ShopKind::PetAdoption => vec![
            make(
                "pet_dog_1",
                "Adopt Dog",
                "Household dog",
                399,
                CurrencyKind::Simoleons,
                false,
            ),
            make(
                "pet_cat_1",
                "Adopt Cat",
                "Household cat",
                399,
                CurrencyKind::Simoleons,
                false,
            ),
            make(
                "pet_collar_1",
                "Pet Collar",
                "Pet accessory",
                50,
                CurrencyKind::Simoleons,
                false,
            ),
        ],
        ShopKind::StudioWardrobe => vec![
            make(
                "st_wardrobe_1",
                "Red Carpet Look",
                "Studio wardrobe",
                400,
                CurrencyKind::Simoleons,
                true,
            ),
            make(
                "st_wardrobe_2",
                "Stage Outfit",
                "Studio wardrobe",
                550,
                CurrencyKind::Simoleons,
                true,
            ),
        ],
        ShopKind::MagicVendor => vec![
            make(
                "mt_ing_1",
                "Spell Reagent I",
                "Magic ingredient",
                21,
                CurrencyKind::MagiCoins,
                false,
            ),
            make(
                "mt_ing_2",
                "Spell Reagent II",
                "Magic ingredient",
                31,
                CurrencyKind::MagiCoins,
                false,
            ),
            make(
                "mt_ing_3",
                "Spell Reagent III",
                "Magic ingredient",
                27,
                CurrencyKind::MagiCoins,
                false,
            ),
            make(
                "mt_ing_4",
                "Spell Reagent IV",
                "Magic ingredient",
                21,
                CurrencyKind::MagiCoins,
                false,
            ),
        ],
    }
}

pub(super) fn panel_mode_for(mode: Mode) -> PanelMode {
    match mode {
        Mode::Live => PanelMode::Live,
        Mode::Buy => PanelMode::Buy,
        Mode::Build => PanelMode::Build,
        Mode::Options => PanelMode::Options,
    }
}

pub(super) fn ui_mode(mode: PanelMode) -> Mode {
    match mode {
        PanelMode::Live => Mode::Live,
        PanelMode::Build => Mode::Build,
        PanelMode::Buy => Mode::Buy,
        PanelMode::Options | PanelMode::Camera => Mode::Options,
    }
}

/// The control the tutorial marker is over: the target of a UI Effect
/// highlight (opcode 34, `0x476485` / `0x47690d` / `0x4769c3`), each of
/// which calls the control's slot `+0x160` (`0x5de13f`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerTarget {
    /// A panel control by its ID.
    Button(i16),
    /// A family portrait by its person's GUID.
    Portrait(u32),
    /// The first relationship control, whoever it shows (`0x4769ca`).
    Relationship,
}

/// The one tutorial highlight marker (`cTSWinTutorialHighlight`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TutorialMarker {
    pub(super) target: MarkerTarget,
    /// The presentation clock when its animation last started.
    pub(super) shown_us: u64,
    /// Hidden by a modal dialog (`0x5dab61`), to be shown again after it.
    pub(super) hidden_by_modal: bool,
}

/// Where the laid-out control `target` is, if it is laid out.
pub(super) fn marker_target_rect(
    items: &[sims_ui::hud::Item],
    target: MarkerTarget,
) -> Option<sims_ui::frame::Rect> {
    use sims_ui::hud::Kind;
    items
        .iter()
        .find(|item| match (&item.kind, target) {
            (
                Kind::Button { id, .. } | Kind::Toggle { id, .. } | Kind::Cell { id, .. },
                MarkerTarget::Button(k),
            ) => i16::try_from(*id).is_ok_and(|id| id == k),
            (Kind::Pause { .. }, MarkerTarget::Button(k)) => {
                i16::try_from(sims_ui::hud::id::PAUSE).is_ok_and(|id| id == k)
            }
            (Kind::Portrait { guid, .. }, MarkerTarget::Portrait(g)) => *guid == g,
            (Kind::Relation { .. }, MarkerTarget::Relationship) => true,
            _ => false,
        })
        .map(|item| item.rect)
}
