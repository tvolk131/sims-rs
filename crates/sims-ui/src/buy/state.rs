//! What Buy Mode shows: the zone, the category path, the page and the sort.

use super::*;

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
