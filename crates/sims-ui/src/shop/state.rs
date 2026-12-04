//! [`ShopPickerDialog`]'s open / close, selection, scrolling and submit
//! state.

use super::{
    CARD_HEIGHT, ChoiceDialog, ChoiceMetrics, CurrencyKind, ShopCommand, ShopItem,
    ShopPickerDialog, ShopSnapshot,
};
use std::sync::OnceLock;

impl ShopPickerDialog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn scroll_offset(&self) -> usize {
        self.scroll_offset
    }

    /// Opens the picker dialog and resets transient pointer/scroll state.
    pub fn open(&mut self) {
        self.open = true;
        self.scroll_offset = 0;
        self.follow_selection = false;
        self.hovered = None;
        self.pointer = None;
        self.pressed = None;
        self.pressed_item = None;
        self.pressed_metrics = None;
        self.choice_metrics = OnceLock::new();
    }

    /// Closes the picker dialog and clears transient pointer state.
    pub fn close(&mut self) {
        self.open = false;
        self.follow_selection = false;
        self.hovered = None;
        self.pointer = None;
        self.pressed = None;
        self.pressed_item = None;
        self.pressed_metrics = None;
        self.choice_metrics = OnceLock::new();
    }

    /// Measures `choice`'s title and buttons now
    /// ([`ChoiceMetrics::measure`]) and keeps them as the dialog's, as
    /// native does when it makes the dialog: the pet's measures its title
    /// (`0x521a30..0x521a60`) and makes its buttons (`0x521abc..
    /// 0x521b27`), then lays the window, title and buttons out
    /// (`0x521b2a..0x521d0c`) and the area, arrows and view
    /// (`0x521e41..0x521f7d`), all before any input or draw reaches it.
    ///
    /// [`ShopPickerDialog::draw`] measures on its own on the first draw
    /// after [`ShopPickerDialog::open`]; a host that calls this right
    /// after `open` has the measured layout, and with it the pet view's
    /// size ([`ShopPickerDialog::choice_view_size`]), before then. The
    /// draw keeps these measures. Returns them.
    pub fn measure_choice(
        &mut self,
        choice: ChoiceDialog,
        strings: &super::ShopStrings,
        art: &crate::art::Art,
    ) -> ChoiceMetrics {
        let metrics = ChoiceMetrics::measure(choice, strings, art);
        self.choice_metrics = OnceLock::from((choice, metrics));
        metrics
    }

    /// The measures a choice dialog's layout takes: those taken since it
    /// opened ([`ShopPickerDialog::measure_choice`], or its first draw),
    /// or [`ChoiceMetrics::default`].
    pub fn choice_metrics(&self, choice: ChoiceDialog) -> ChoiceMetrics {
        match self.choice_metrics.get() {
            Some(&(measured, metrics)) if measured == choice => metrics,
            _ => ChoiceMetrics::default(),
        }
    }

    /// Selects an item by ID.
    pub fn select_item(&mut self, item_id: impl Into<String>) {
        self.selected_item_id = Some(item_id.into());
        self.follow_selection = true;
    }

    /// Chooses no item. A choice dialog then shows the person as they
    /// are, its OK answers [`ShopCommand::NoSelection`], and its arrows
    /// start from before the first item (`0x40d1bb`: next from `-1` is
    /// item 0; previous wraps to the last).
    pub fn clear_selection(&mut self) {
        self.selected_item_id = None;
        self.follow_selection = false;
    }

    /// The item a choice dialog shows, if any (no fallback to the first).
    pub fn chosen_item<'a>(&self, snapshot: &'a ShopSnapshot) -> Option<&'a ShopItem> {
        let id = self.selected_item_id.as_deref()?;
        snapshot.items.iter().find(|i| i.id == id)
    }

    /// Returns the currently selected item, defaulting to the first item when
    /// none is selected or the stored ID is no longer present.
    pub fn selected_item<'a>(&self, snapshot: &'a ShopSnapshot) -> Option<&'a ShopItem> {
        if let Some(id) = self.selected_item_id.as_deref()
            && let Some(item) = snapshot.items.iter().find(|i| i.id == id)
        {
            return Some(item);
        }
        snapshot.items.first()
    }

    pub(super) fn selected_index(&self, snapshot: &ShopSnapshot) -> Option<usize> {
        if snapshot.items.is_empty() {
            return None;
        }
        if let Some(id) = self.selected_item_id.as_deref()
            && let Some(idx) = snapshot.items.iter().position(|i| i.id == id)
        {
            return Some(idx);
        }
        Some(0)
    }

    pub(super) fn effective_scroll(&self, snapshot: &ShopSnapshot, capacity: usize) -> usize {
        let max_scroll = snapshot.items.len().saturating_sub(capacity);
        let mut scroll = self.scroll_offset.min(max_scroll);
        if self.follow_selection
            && let Some(idx) = self.selected_index(snapshot)
        {
            if idx < scroll {
                scroll = idx;
            } else if idx >= scroll + capacity {
                scroll = (idx + 1).saturating_sub(capacity).min(max_scroll);
            }
        }
        scroll
    }

    /// Moves selection to the previous item.
    pub fn select_prev(&mut self, snapshot: &ShopSnapshot) -> bool {
        let Some(idx) = self.selected_index(snapshot) else {
            return false;
        };
        if idx == 0 {
            return false;
        }
        let next = idx - 1;
        self.selected_item_id = Some(snapshot.items[next].id.clone());
        self.follow_selection = true;
        if next < self.scroll_offset {
            self.scroll_offset = next;
        }
        true
    }

    /// Moves selection to the next item.
    pub fn select_next(&mut self, snapshot: &ShopSnapshot) -> bool {
        let Some(idx) = self.selected_index(snapshot) else {
            return false;
        };
        if idx + 1 >= snapshot.items.len() {
            return false;
        }
        let next = idx + 1;
        self.selected_item_id = Some(snapshot.items[next].id.clone());
        self.follow_selection = true;
        true
    }

    /// Scrolls the item list by `delta_rows` (positive scrolls down).
    pub fn scroll(
        &mut self,
        delta_rows: i32,
        frame_size: [u32; 2],
        snapshot: &ShopSnapshot,
    ) -> bool {
        let layout = self.layout(frame_size, snapshot);
        let capacity = (layout.list_area.height / CARD_HEIGHT).max(1) as usize;
        let max_scroll = snapshot.items.len().saturating_sub(capacity);
        let current = self.effective_scroll(snapshot, capacity);
        self.follow_selection = false;
        let next = if delta_rows >= 0 {
            current.saturating_add(delta_rows as usize).min(max_scroll)
        } else {
            current.saturating_sub(delta_rows.unsigned_abs() as usize)
        };
        // Stored even when the list does not move, so the offset is the
        // one on show once the selection stops leading it.
        self.scroll_offset = next;
        // The list moved under a still pointer when this differs: the draw
        // lights the card under the kept pointer in the layout it draws.
        next != current
    }

    /// Returns `true` when the selected item supports Try-On and is available.
    pub fn can_try_on_selected(&self, snapshot: &ShopSnapshot) -> bool {
        self.selected_item(snapshot).is_some_and(|item| {
            !item.id.trim().is_empty() && item.available && item.supports_try_on
        })
    }

    /// Returns `true` when the selected item is available, not already owned,
    /// has a non-negative price, and is affordable in its currency.
    pub fn can_buy_selected(&self, snapshot: &ShopSnapshot) -> bool {
        self.selected_item(snapshot).is_some_and(|item| {
            !item.id.trim().is_empty()
                && item.available
                && !item.owned
                && snapshot.wallet.can_afford(item.price, item.currency)
        })
    }

    /// Human-readable affordability / status reason for the selected item.
    pub fn selected_status_hint(&self, snapshot: &ShopSnapshot) -> Option<&'static str> {
        let item = self.selected_item(snapshot)?;
        if !item.available {
            return Some("Currently unavailable");
        }
        if item.owned {
            return Some("Already owned");
        }
        if item.price < 0 {
            return Some("Invalid price");
        }
        if !snapshot.wallet.can_afford(item.price, item.currency) {
            return Some(match item.currency {
                CurrencyKind::Simoleons => "Insufficient Simoleons",
                CurrencyKind::MagiCoins => "Insufficient MagiCoins",
            });
        }
        None
    }

    /// Handles `Enter` key submission (buys the selected item if affordable).
    pub fn submit(&self, snapshot: &ShopSnapshot) -> Option<ShopCommand> {
        if !self.open {
            return None;
        }
        if snapshot.choice.is_some() && self.chosen_item(snapshot).is_none() {
            return Some(ShopCommand::NoSelection);
        }
        if !self.can_buy_selected(snapshot) {
            return None;
        }
        let item = self.selected_item(snapshot)?;
        Some(ShopCommand::Buy {
            item_id: item.id.clone(),
            currency: item.currency,
            price: item.price,
        })
    }

    /// Handles `Escape` key press (closes dialog and emits `Cancel`).
    pub fn escape(&mut self) -> Option<ShopCommand> {
        if !self.open {
            return None;
        }
        self.close();
        Some(ShopCommand::Cancel)
    }
}
