//! The shop picker's view model, commands, hit targets, layout and
//! choice-dialog measures.

use super::{BUTTON_FONT, ShopStrings, TITLE_FONT};
use crate::art::Art;
use crate::dialog::BUTTON;
use crate::frame::Rect;
use sims_formats::bitmap::Image;

#[cfg(doc)]
use super::ShopPickerDialog;

/// Wardrobe category for Downtown boutiques and Studio Town racks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WardrobeCategory {
    #[default]
    Formal,
    Swimwear,
    Pajamas,
    Winterwear,
    Everyday,
}

/// The native choice dialogs, which show one 3D preview between two
/// arrows instead of a list (see [`ShopPickerDialog::layout`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoiceDialog {
    /// `cWinClothingChoiceDlg` (`0x5090d0`, `STR# 220`): the Wardrobe.
    Clothing,
    /// `cWinCharmDlg` (`0x536a6b`, `STR# 273`): Charm Transform.
    Charm,
    /// The pet choice dialog (`0x521911`, `STR# 221`).
    Pet,
}

/// Destination / vendor picker variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShopKind {
    DowntownBoutique(WardrobeCategory),
    VacationKiosk,
    PetAdoption,
    StudioWardrobe,
    MagicVendor,
}

impl Default for ShopKind {
    fn default() -> Self {
        Self::DowntownBoutique(WardrobeCategory::Formal)
    }
}

/// Currency accepted for a shop item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CurrencyKind {
    /// Standard Simoleons (`§`).
    #[default]
    Simoleons,
    /// Magic Town MagiCoins (`MC`).
    MagiCoins,
}

impl CurrencyKind {
    /// Formats a non-negative price in this currency (`§120` or `25 MC`).
    pub fn format_price(self, amount: i32) -> String {
        let clamped = amount.max(0);
        match self {
            Self::Simoleons => format!("\u{00a7}{clamped}"),
            Self::MagiCoins => format!("{clamped} MC"),
        }
    }
}

/// Household currency balances used for live affordability checks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wallet {
    pub simoleons: i32,
    pub magic_coins: i32,
}

impl Wallet {
    pub const fn balance(self, currency: CurrencyKind) -> i32 {
        match currency {
            CurrencyKind::Simoleons => self.simoleons,
            CurrencyKind::MagiCoins => self.magic_coins,
        }
    }

    /// Returns `true` when `price >= 0` and the household has enough funds in
    /// `currency`.
    pub const fn can_afford(self, price: i32, currency: CurrencyKind) -> bool {
        price >= 0 && self.balance(currency) >= price
    }
}

/// One purchasable or adoptable catalog card displayed in [`ShopPickerDialog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShopItem {
    /// Opaque item/outfit/pet/ingredient ID passed back in [`ShopCommand`].
    pub id: String,
    pub name: String,
    pub description: String,
    /// Cost in `currency` (negative values are rejected as unpurchasable).
    pub price: i32,
    pub currency: CurrencyKind,
    /// Optional thumbnail/portrait bitmap drawn aspect-preserving in the card.
    pub icon: Option<Image>,
    /// Whether this item supports the `Try On` preview action (e.g. outfits).
    pub supports_try_on: bool,
    /// Whether the household/Sim already owns this item.
    pub owned: bool,
    /// Whether the item is currently in stock / eligible for purchase.
    pub available: bool,
}

/// Read-only view model for [`ShopPickerDialog`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShopSnapshot {
    pub kind: ShopKind,
    /// Optional explicit title overriding [`ShopStrings::title_for`].
    pub title_override: Option<String>,
    /// Optional explicit Buy/Confirm button label overriding [`ShopStrings::buy_label_for`].
    pub buy_label_override: Option<String>,
    /// Optional name of the shopping Sim.
    pub shopper_name: Option<String>,
    pub wallet: Wallet,
    pub items: Vec<ShopItem>,
    /// Currently previewed item ID, if the Sim is trying something on.
    pub tried_on_item_id: Option<String>,
    /// Live 3D Sim turntable preview image rendered for Try-On.
    pub preview_image: Option<Image>,
    /// Optional caption or fallback status shown inside the 3D preview pane.
    pub preview_label: Option<String>,
    /// When `true`, hides the Simoleon/MagiCoin wallet bar, per-item price tags,
    /// and disabled `Try On` button so non-monetary pickers (e.g. `.FAM` family
    /// import or free charm/wardrobe selectors) never display a bogus `$0` wallet.
    pub hide_wallet_and_prices: bool,
    /// Draws the native choice dialog instead of the list.
    pub choice: Option<ChoiceDialog>,
    /// A choice dialog's body shapes, one per item: the three characters
    /// of its suit name after the first six (`b004mafit_01` → `fit`), which
    /// the clothing dialog's arrows match against the shown item's
    /// (`0x40d1e5`, `0x40d24f`, compared with `strcmp` at `0x40d280`).
    /// Empty when the arrows skip nothing: the pet and Charm dialogs.
    pub body_shapes: Vec<String>,
}

/// Typed commands emitted by [`ShopPickerDialog`] for `sims-game` / `sims-vm`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShopCommand {
    /// Preview the selected item (e.g. outfit try-on).
    TryOn { item_id: String },
    /// Rotate the live 3D Try-On Sim preview by `delta_deg` degrees.
    RotatePreview(i16),
    /// Purchase or adopt the selected item.
    Buy {
        item_id: String,
        currency: CurrencyKind,
        price: i32,
    },
    /// Close the shop picker without purchasing.
    Cancel,
    /// A choice dialog's OK while none of its items is in the view: native
    /// answers index `-1` (`0x5098b3`: `0x56d852` finds no item equal to the
    /// view's outfit). What `-1` means is the caller's: the pet dialog's
    /// `-1` makes Make New Character draw a random breed
    /// (`0x44b064..0x44b09b`).
    NoSelection,
}

/// Interactive hit targets inside [`ShopPickerDialog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShopHit {
    ItemCard(usize),
    /// A choice dialog's previous arrow (`kClothingDialogPrevious`).
    PreviousItem,
    /// A choice dialog's next arrow (`kClothingDialogNext`).
    NextItem,
    ScrollUp,
    ScrollDown,
    RotateLeft,
    RotateRight,
    TryOnButton,
    BuyButton,
    CancelButton,
}

/// Computed screen-space geometry for [`ShopPickerDialog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShopLayout {
    pub dialog: Rect,
    pub title_bar: Rect,
    pub wallet_bar: Rect,
    pub list_area: Rect,
    /// Visible item cards `(item_index, card_rect)`.
    pub visible_cards: Vec<(usize, Rect)>,
    pub scroll_up: Option<Rect>,
    pub scroll_down: Option<Rect>,
    /// Optional right-hand 3D Sim Try-On preview pane.
    pub preview_pane: Option<Rect>,
    pub rotate_left_btn: Option<Rect>,
    pub rotate_right_btn: Option<Rect>,
    /// A choice dialog's arrows either side of its 3D view.
    pub previous_btn: Option<Rect>,
    pub next_btn: Option<Rect>,
    pub detail_bar: Rect,
    pub try_on_btn: Rect,
    pub buy_btn: Rect,
    pub cancel_btn: Rect,
}

impl ShopLayout {
    /// Returns the interactive control under `(x, y)`, if any.
    pub fn hit(&self, x: i32, y: i32) -> Option<ShopHit> {
        if self.scroll_up.is_some_and(|r| r.contains(x, y)) {
            return Some(ShopHit::ScrollUp);
        }
        if self.scroll_down.is_some_and(|r| r.contains(x, y)) {
            return Some(ShopHit::ScrollDown);
        }
        if self.rotate_left_btn.is_some_and(|r| r.contains(x, y)) {
            return Some(ShopHit::RotateLeft);
        }
        if self.rotate_right_btn.is_some_and(|r| r.contains(x, y)) {
            return Some(ShopHit::RotateRight);
        }
        if self.previous_btn.is_some_and(|r| r.contains(x, y)) {
            return Some(ShopHit::PreviousItem);
        }
        if self.next_btn.is_some_and(|r| r.contains(x, y)) {
            return Some(ShopHit::NextItem);
        }
        for &(idx, rect) in &self.visible_cards {
            if rect.contains(x, y) {
                return Some(ShopHit::ItemCard(idx));
            }
        }
        if self.try_on_btn.contains(x, y) {
            return Some(ShopHit::TryOnButton);
        }
        if self.buy_btn.contains(x, y) {
            return Some(ShopHit::BuyButton);
        }
        if self.cancel_btn.contains(x, y) {
            return Some(ShopHit::CancelButton);
        }
        None
    }
}

/// What a choice dialog measures when it is made, which sizes its
/// window: the title's box and the two buttons' widths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChoiceMetrics {
    /// The title's box, width then height: the title's width in
    /// [`TITLE_FONT`] plus 5, and the font's line (`0x50921a..0x50924a`,
    /// the charm's `0x536d3d`, the pet's `0x521a54`: the measure's right
    /// edge takes the 5, its bottom nothing).
    pub title: [i32; 2],
    /// OK's width (`0x5e5214`, a standard button).
    pub ok_width: i32,
    /// Cancel's width.
    pub cancel_width: i32,
}

impl Default for ChoiceMetrics {
    /// Without fonts: no title width, a 20-pixel title line and buttons of
    /// the least width, 100 (`0x5e7e13`), which the shipped labels fit.
    fn default() -> Self {
        Self {
            title: [0, 20],
            ok_width: 100,
            cancel_width: 100,
        }
    }
}

impl ChoiceMetrics {
    /// Measures `choice`'s title and buttons with `art`'s fonts.
    ///
    /// The title takes [`TITLE_FONT`] (falling back to the 12-point font,
    /// then the 10-point one). A standard button (`0x5e7d90` ->
    /// `0x5f745c`) is its label's box width in the 12-point font (the
    /// 10-point one, which its label is then painted in, without it) plus
    /// twice the room either side of a `WinBtn` cell's middle less 10
    /// (`2 * ((cell - 1) / 2 - 10)`: 44 for the shipped 65-wide cells),
    /// and never under 100 (`0x5e7e13`).
    pub fn measure(choice: ChoiceDialog, strings: &ShopStrings, art: &Art) -> Self {
        let fallback = Self::default();
        let title = [TITLE_FONT, 12, 10]
            .into_iter()
            .find_map(|size| art.font(size))
            .map_or(fallback.title, |font| {
                [
                    font.width(strings.choice_title(choice)).saturating_add(5),
                    font.line_height,
                ]
            });
        let cell = art
            .image(BUTTON)
            .filter(|strip| strip.width >= 4)
            .map_or(65, |strip| (strip.width / 4) as i32);
        let pad = 2 * ((cell - 1) / 2 - 10);
        // The paint's fallback font when the 12-point one is missing.
        let button_font = [BUTTON_FONT, 10]
            .into_iter()
            .find_map(|size| art.font(size));
        let button = |label: &str| {
            let text = button_font.map_or(0, |font| font.box_width(label));
            text.saturating_add(pad).max(100)
        };
        Self {
            title,
            ok_width: button(&strings.ok),
            cancel_width: button(strings.choice_cancel(choice)),
        }
    }
}
