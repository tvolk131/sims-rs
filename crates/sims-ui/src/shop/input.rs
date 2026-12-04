//! [`ShopPickerDialog`]'s pointer handling and the choice dialogs'
//! arrows.

use super::{ShopCommand, ShopHit, ShopPickerDialog, ShopSnapshot};

impl ShopPickerDialog {
    /// Updates hover state for `(x, y)`.
    pub fn pointer_move(&mut self, frame_size: [u32; 2], snapshot: &ShopSnapshot, x: i32, y: i32) {
        if !self.open {
            self.hovered = None;
            self.pointer = None;
            return;
        }
        self.pointer = Some([x, y]);
        let layout = self.layout(frame_size, snapshot);
        self.hovered = layout.hit(x, y);
    }

    /// Updates hover state for `(x, y)` and returns `true` only if what
    /// the draw lights changed.
    ///
    /// The comparison is between what the draw shows: the item card under
    /// the kept pointer in the current layout (a keyboard selection the
    /// list follows moves the cards under a still pointer), and the other
    /// controls by the hover the last pointer event measured.
    pub fn pointer_move_changed(
        &mut self,
        frame_size: [u32; 2],
        snapshot: &ShopSnapshot,
        x: i32,
        y: i32,
    ) -> bool {
        let before = self.drawn_hover(&self.layout(frame_size, snapshot));
        self.pointer_move(frame_size, snapshot, x, y);
        self.drawn_hover(&self.layout(frame_size, snapshot)) != before
    }

    /// Clears transient hover highlight when the pointer leaves the window,
    /// preserving any active press capture. Returns `true` if a hover or
    /// the kept pointer (which the draw lights a card under) was cleared.
    pub fn clear_hover(&mut self) -> bool {
        let had_pointer = self.pointer.take().is_some();
        self.hovered.take().is_some() || had_pointer
    }

    /// Handles pointer press; returns `true` if captured by the dialog.
    pub fn pointer_down(
        &mut self,
        frame_size: [u32; 2],
        snapshot: &ShopSnapshot,
        x: i32,
        y: i32,
    ) -> bool {
        if !self.open {
            return false;
        }
        let layout = self.layout(frame_size, snapshot);
        let hit = layout.hit(x, y);
        self.pointer = Some([x, y]);
        self.hovered = hit;
        self.pressed = hit;
        self.pressed_metrics = snapshot
            .choice
            .filter(|_| hit.is_some())
            .map(|choice| self.choice_metrics(choice));
        self.pressed_item = match hit {
            Some(ShopHit::BuyButton | ShopHit::TryOnButton) => self
                .selected_item(snapshot)
                .map(|i| (i.id.clone(), i.currency, i.price)),
            Some(ShopHit::ItemCard(idx)) => snapshot
                .items
                .get(idx)
                .map(|i| (i.id.clone(), i.currency, i.price)),
            _ => None,
        };
        hit.is_some() || layout.dialog.contains(x, y)
    }

    /// Handles pointer release, emitting a [`ShopCommand`] when an enabled
    /// button is activated.
    pub fn pointer_up(
        &mut self,
        frame_size: [u32; 2],
        snapshot: &ShopSnapshot,
        x: i32,
        y: i32,
    ) -> Option<ShopCommand> {
        if !self.open {
            return None;
        }
        let pressed_metrics = self.pressed_metrics.take();
        let pressed = self.pressed.take()?;
        let pressed_item = self.pressed_item.take();
        let layout = self.layout_with(frame_size, snapshot, pressed_metrics);
        let released = layout.hit(x, y);
        self.pointer = Some([x, y]);
        self.hovered = released;
        if released != Some(pressed) {
            return None;
        }
        match pressed {
            ShopHit::ItemCard(idx) => {
                if let Some(item) = snapshot.items.get(idx)
                    && pressed_item
                        .as_ref()
                        .is_some_and(|(id, _, _)| id == &item.id)
                {
                    self.selected_item_id = Some(item.id.clone());
                    self.follow_selection = false;
                }
                None
            }
            ShopHit::PreviousItem => self.choose(snapshot, false),
            ShopHit::NextItem => self.choose(snapshot, true),
            ShopHit::ScrollUp => {
                self.scroll(-1, frame_size, snapshot);
                None
            }
            ShopHit::ScrollDown => {
                self.scroll(1, frame_size, snapshot);
                None
            }
            ShopHit::RotateLeft => snapshot
                .preview_image
                .is_some()
                .then_some(ShopCommand::RotatePreview(-45)),
            ShopHit::RotateRight => snapshot
                .preview_image
                .is_some()
                .then_some(ShopCommand::RotatePreview(45)),
            ShopHit::TryOnButton => {
                let (expected_id, _, _) = pressed_item?;
                if !self.can_try_on_selected(snapshot) {
                    return None;
                }
                self.selected_item(snapshot)
                    .filter(|item| item.id == expected_id)
                    .map(|item| ShopCommand::TryOn {
                        item_id: item.id.clone(),
                    })
            }
            ShopHit::BuyButton => {
                if snapshot.choice.is_some() && self.chosen_item(snapshot).is_none() {
                    return Some(ShopCommand::NoSelection);
                }
                let (expected_id, expected_currency, expected_price) = pressed_item?;
                if !self.can_buy_selected(snapshot) {
                    return None;
                }
                self.selected_item(snapshot)
                    .filter(|item| {
                        item.id == expected_id
                            && item.currency == expected_currency
                            && item.price == expected_price
                    })
                    .map(|item| ShopCommand::Buy {
                        item_id: item.id.clone(),
                        currency: item.currency,
                        price: item.price,
                    })
            }
            ShopHit::CancelButton => {
                self.close();
                Some(ShopCommand::Cancel)
            }
        }
    }

    /// A choice dialog's arrow: the next or previous item, wrapping at
    /// either end as native does (`0x40d229` past the last goes to the
    /// first, `0x40d360` before the first goes to the last).
    ///
    /// With [`ShopSnapshot::body_shapes`], items of another body shape than
    /// the shown one are passed over (`0x40d27a..0x40d28c`); an arrow that
    /// comes back to the shown item without finding one leaves the view as
    /// it is (`0x40d222`). With no item shown, next goes to the first item
    /// and previous to the last, unfiltered (native reads a shape from
    /// before its list there).
    ///
    /// The item moved to is always tried on, so the view (or its fallback)
    /// follows the selection even when no picture can be rendered. None
    /// when there is nothing to move to.
    pub fn choose(&mut self, snapshot: &ShopSnapshot, next: bool) -> Option<ShopCommand> {
        let count = snapshot.items.len();
        if count == 0 {
            return None;
        }
        let current = self
            .chosen_item(snapshot)
            .and_then(|item| snapshot.items.iter().position(|i| i.id == item.id));
        let step = |idx: usize| {
            if next {
                (idx + 1) % count
            } else {
                (idx + count - 1) % count
            }
        };
        let to = match current {
            Some(idx) => {
                let shapes = (snapshot.body_shapes.len() == count).then_some(&snapshot.body_shapes);
                let mut to = step(idx);
                while to != idx && shapes.is_some_and(|shapes| shapes[to] != shapes[idx]) {
                    to = step(to);
                }
                if to == idx {
                    return None;
                }
                to
            }
            None if next => 0,
            None => count - 1,
        };
        let item = &snapshot.items[to];
        self.select_item(item.id.clone());
        Some(ShopCommand::TryOn {
            item_id: item.id.clone(),
        })
    }
}
