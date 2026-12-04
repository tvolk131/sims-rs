//! Hovering, and what the pointer is over.

use super::*;

impl Game {
    /// Moves the pointer to `point`. When it first reaches an object on
    /// the lot in Live mode, the selected Sim's pie menu on it is listed, as
    /// the original lists it then (0x48c834); listing changes the lot. In Buy
    /// mode, hovering over the house view activates and moves (or drag-rotates)
    /// the placement cursor (`0x487d3d`, `0x485a2e`), while moving onto the
    /// panel hides it (`0x487d4e`). A point outside the canvas is treated as
    /// [`Game::leave`].
    pub fn hover(&mut self, point: [i32; 2]) -> bool {
        if self.travel_splash.is_some() {
            return false;
        }
        if self.camera_dragging {
            return false;
        }
        let in_view = self.in_view(point);
        let overlay_hover_changed = self.pointer.and_then(|p| self.coop_overlay_buttons.hit(p))
            != in_view
                .then(|| self.coop_overlay_buttons.hit(point))
                .flatten();
        if let Some(dialog) = self.help_dialog.as_mut().filter(|dialog| dialog.is_open()) {
            self.pointer = in_view.then_some(point);
            return dialog.drag(point, self.view.size, &self.hud.art) || overlay_hover_changed;
        }
        if self.edit_bio_dialog.is_some() {
            self.pointer = in_view.then_some(point);
            return self.edit_bio_hover(Some(point)) || overlay_hover_changed;
        }
        if let Some(dialog) = self.budget_dialog.as_mut() {
            self.pointer = in_view.then_some(point);
            return dialog.drag(point, self.view.size) || overlay_hover_changed;
        }
        if !in_view {
            return self.leave();
        }
        let pointed_before = self.pointed();
        let entered_balloon = self.enters_balloon_from_the_lot(point);
        self.pointer = Some(point);
        if entered_balloon {
            self.edge_scroll_rem = None;
        }
        if self.coop_lobby.is_open() {
            let size = [
                self.view.size[0].max(1) as u32,
                self.view.size[1].max(1) as u32,
            ];
            if self
                .coop_lobby
                .hover_unchanged_at(size, point[0], point[1], self.coop.is_hosting())
            {
                return overlay_hover_changed;
            }
            let snap = self.coop_snapshot();
            return self
                .coop_lobby
                .pointer_move_changed(size, &snap, point[0], point[1])
                || overlay_hover_changed;
        }
        if self.shop_dialog.is_open() {
            if let Some(snapshot) = &self.shop_snapshot {
                let size = [
                    self.view.size[0].max(1) as u32,
                    self.view.size[1].max(1) as u32,
                ];
                return self
                    .shop_dialog
                    .pointer_move_changed(size, snapshot, point[0], point[1])
                    || overlay_hover_changed;
            }
            return overlay_hover_changed;
        }
        if self.phonebook_dialog.is_open() {
            if let Some(snapshot) = &self.phonebook_snapshot {
                let size = [
                    self.view.size[0].max(1) as u32,
                    self.view.size[1].max(1) as u32,
                ];
                return self
                    .phonebook_dialog
                    .pointer_move_changed(size, snapshot, point[0], point[1])
                    || overlay_hover_changed;
            }
            return overlay_hover_changed;
        }
        if self.book_dialog.is_open() {
            if let Some(snapshot) = &self.book_snapshot {
                let size = [
                    self.view.size[0].max(1) as u32,
                    self.view.size[1].max(1) as u32,
                ];
                return self
                    .book_dialog
                    .pointer_move_changed(size, snapshot, point[0], point[1])
                    || overlay_hover_changed;
            }
            return overlay_hover_changed;
        }
        if self.picker_notice_open() {
            return self.hud.hover_dialog(Some(point)) || overlay_hover_changed;
        }
        if let Some(picker) = &mut self.destination_picker {
            return picker.hover(self.view.size, point, self.clock_us) || overlay_hover_changed;
        }
        let mut redraw = self.hud.hover(point) || overlay_hover_changed;
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        redraw |= self.highlight(point);
        redraw |= self.refresh_mode_hover(point);
        // The cutaway follows the rooms the pointer passes over, while
        // the cutaway is on and the pointer is over the lot.
        if !self.over_panel(point) && self.view.camera.walls == Walls::Cutaway {
            let camera = self.view.camera;
            self.view
                .camera
                .focus
                .point(&self.lot_shape, &camera, point);
            redraw |= self.view.camera.focus != camera.focus;
        }
        if self.drawn_camera.walls == Walls::Cutaway && self.drawn_camera.focus.tool.is_some() {
            let tool_point = (!self.over_panel(point)).then_some(point);
            redraw |= self.drawn_camera.focus.pointer != tool_point;
        }
        redraw
            || self.pointed() != pointed_before
            || (self.pick_buffers_stale() && !self.over_panel(point))
    }
}

impl Game {
    /// Whether a move to `point` takes the pointer from the lot proper onto
    /// an open help balloon over it. The lot view's leave (`0x4d2436`)
    /// resets its edge scroller (`0x4d5173`) unless the pointer goes to the
    /// control panel, and the balloon's enter (`0x5dd9e9` → `0x4d24b7`)
    /// hands the move back to the lot view, which enters its scroll mode
    /// afresh: in the edge band that ends the follow again (`0x4d53f7`). A
    /// move from the panel, between balloons or off a balloon does not.
    fn enters_balloon_from_the_lot(&self, point: [i32; 2]) -> bool {
        let items = self.hud.items();
        let on_lot = |at: [i32; 2]| !self.over_panel(at) && !sims_ui::hud::on_balloon(items, at);
        self.pointer.is_some_and(on_lot)
            && sims_ui::hud::on_balloon(items, point)
            && !self.over_panel(point)
    }

    pub(in crate::game) fn pointed_person(&self) -> Option<u16> {
        let object = self.pointed_live()?;
        self.lot.world().objects.get(&object)?.person.as_ref()?;
        Some(object)
    }

    /// The object or person the original lights as under the pointer
    /// (object `+0x114` bit 0), if any.
    ///
    /// In Live mode, the object the pie menu was listed on when the
    /// pointer reached it, if the selected Sim has something to do there
    /// (`0x48c834`: with nothing, the original sets bit 3, the 0.8 light,
    /// which is not drawn here), or the open pie menu's object.
    ///
    /// In Buy mode (and in Build mode with a catalog object in hand), the
    /// buy tool's (`0x485a2e` → `0x486d95`): the object in hand while the
    /// pointer is over the house (`0x485cbd`, cleared as it is put down
    /// at `0x48716c`), or with nothing in hand the object under the
    /// pointer (`0x485aee..0x485b15`). Shift changes nothing (its read at
    /// `0x485a3f` is discarded). Control does, with a door or window in
    /// hand (modes 3 and 4 with `+0x77`, `+0x79` at `0x485a7c`): the
    /// door/window drag's move marks the wall object `0x4a68a5` finds
    /// (`0x485ae7` → `0x485b08` → `0x486d95(id, 1)`: bit 0, drawn here,
    /// and bit 4, which nothing reads), not the object in hand, which is
    /// off the lot; with nothing found, nothing ([`Game::wall_sale_marked`]).
    /// A co-op preview is otherwise not followed; a person under the
    /// pointer in Buy mode lights nothing here.
    pub(in crate::game) fn pointed(&self) -> Option<u16> {
        match self.hud.controls.mode {
            Mode::Live => self.pointed_live(),
            Mode::Buy | Mode::Build => self.pointed_buy(),
            _ => None,
        }
    }

    fn pointed_live(&self) -> Option<u16> {
        if let Some(menu) = &self.hud.menu {
            return Some(menu.object);
        }
        if self.camera_dragging
            || self.hud.controls.mode != Mode::Live
            || self.shell_modal
            || self.shop_dialog.is_open()
            || self.cheat_console_open()
        {
            return None;
        }
        let point = self.pointer?;
        if self.over_panel(point) {
            return None;
        }
        let (_, object, listing) = self.listed.as_ref()?;
        if listing.as_ref().ok()?.entries.is_empty() {
            return None;
        }
        Some(*object)
    }

    fn pointed_buy(&self) -> Option<u16> {
        if self.shell_modal
            || self.shop_dialog.is_open()
            || self.cheat_console_open()
            || self.has_dialog()
            || self.stopped.is_some()
        {
            return None;
        }
        if let Some(found) = self.wall_sale_marked() {
            return found;
        }
        if self.coop_buy_preview.is_some() {
            return None;
        }
        if let Some(cursor) = &self.buy_cursor {
            // A drag that left the window keeps its preview, but the
            // pointer is over the house no longer.
            return (self.buy_in_house && self.pointer.is_some()).then_some(cursor.held);
        }
        if self.camera_dragging
            || self.hud.controls.mode != Mode::Buy
            || self.buy_selected.is_some()
        {
            return None;
        }
        let point = self.pointer?;
        if self.over_panel(point) || self.pick_buffers_stale() {
            return None;
        }
        let object = self.under(point)?;
        self.lot
            .world()
            .objects
            .get(&object)
            .is_some_and(|o| o.person.is_none())
            .then_some(object)
    }

    /// Follows the object under the pointer in the frame last drawn: when
    /// it changes to an object, lists the selected Sim's pie menu on it.
    /// Nothing is listed while the pointer is over the panel, a dialog or
    /// a menu, while a modal is up (the lot behind a modal takes no
    /// pointer, and listing runs check trees that change the world), while
    /// right-click camera dragging, or once the lot has stopped. True if a
    /// listing may have changed the lot.
    pub(in crate::game) fn follow(&mut self) -> bool {
        if self.camera_dragging
            || self.hud.controls.mode != Mode::Live
            || self.has_dialog()
            || self.shop_dialog.is_open()
        {
            self.reached = None;
            self.listed = None;
            return false;
        }
        let under = match self.pointer {
            Some(point) if self.stopped.is_none() && !self.over_panel(point) => {
                if self.pick_buffers_stale() {
                    return false;
                }
                self.under(point)
            }
            _ => None,
        };

        if under == self.reached {
            return false;
        }
        self.reached = under;
        self.listed = None;
        under.is_some_and(|object| self.list(object))
    }

    /// For whom and on what the pie menu was listed when the pointer
    /// reached an object, until a click opens it or the pointer leaves.
    pub fn listed(&self) -> Option<(u16, u16)> {
        self.listed
            .as_ref()
            .map(|(person, object, _)| (*person, *object))
    }

    /// Checks again the action of the open pie menu's entry the pointer
    /// at `point` has reached, as the original does each time the pointer
    /// reaches an entry (0x48df28, `Lot::highlight`), which changes the
    /// lot. The action the check leaves is the one choosing the entry
    /// queues. True if the check ran.
    pub(in crate::game) fn highlight(&mut self, point: [i32; 2]) -> bool {
        let Some(menu) = &self.hud.menu else {
            self.highlighted = None;
            return false;
        };
        let entry = menu.highlighted(point);
        if entry == self.highlighted {
            return false;
        }
        self.highlighted = entry;
        entry.is_some_and(|i| self.check_entry(i))
    }

    /// Checks again the action of the open pie menu's entry `i`
    /// (0x48df28, `Lot::highlight`), keeping the action the check leaves
    /// for choosing it. True if the check ran.
    pub(in crate::game) fn check_entry(&mut self, i: usize) -> bool {
        if self.coop.is_active() {
            // Co-op never mutates the shared simulation on local pie hover;
            // `Lot::apply_coop_batch` re-validates on a throwaway probe when
            // `SimActionPick` executes deterministically on every peer.
            return false;
        }
        let Some(menu) = &self.hud.menu else {
            return false;
        };
        let Some(action) = menu.entries.get(i).and_then(|e| e.action.clone()) else {
            return false;
        };
        if self.stopped.is_some() {
            return false;
        }
        let person = menu.person;
        match self.lot.highlight(person, action) {
            Ok(checked) => {
                self.keep_sounds(checked.sounds);
                if let Some(entry) = self.hud.menu.as_mut().and_then(|m| m.entries.get_mut(i)) {
                    entry.action = Some(checked.action);
                }
            }
            Err(e) => self.note = Some(format!("The entry's check did not run: {e}")),
        }
        true
    }

    /// The person or object the pointer at `point` is on in the frame
    /// last drawn, by the original's pointer pick ([`pick::at_over`]).
    pub fn under(&self, point: [i32; 2]) -> Option<u16> {
        // The picture-in-picture window hides the lot under it: it takes
        // the mouse's moves too (0x525be1).
        if self.pip_covers(point) {
            return None;
        }
        let world = self.lot.world();
        pick::at_over(
            &self.lot,
            self.drawn_shape(),
            &self.drawn_camera,
            &self.canvas,
            self.lot_depth_slice(),
            &self.moving_depth,
            &self.people_ids,
            point,
            |id| self.people.is_bob(world, id),
        )
    }
}
