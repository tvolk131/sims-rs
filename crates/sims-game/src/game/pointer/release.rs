//! Releasing the pointer, and the pointer leaving the window.

use super::*;

impl Game {
    /// A left release at `point` (`0x5eb433` in Live mode, `0x4864d0` in Buy
    /// mode, `0x5e4599` for modal dialog buttons, `0x5f62ba` for Sound sliders).
    ///
    /// - Evaluates and ends any active Sound slider drag (`0x5f62ba..0x5f62de`).
    /// - Releases any held modal dialog button (`0x5e4599..0x5e45fc`), activating
    ///   it only when `point` is still inside that button.
    /// - Commits a Buy Mode drag or updates/chooses an open pie menu entry.
    pub fn release(&mut self, point: [i32; 2]) -> Outcome {
        // The button is up (0x5e4563): a label drawn pressed draws again.
        let held = self.hud.controls.pointer_down.take().is_some();
        let mut outcome = self.release_held(point);
        outcome.redraw |= held;
        outcome
    }

    /// [`Game::release`] once the HUD's held button is let go.
    fn release_held(&mut self, point: [i32; 2]) -> Outcome {
        self.lift_pie_repress_button();
        if self.travel_splash.is_some() {
            return Outcome::default();
        }
        if self.help_dialog.as_ref().is_some_and(|d| d.is_open()) {
            let _ = self.release_background_captures();
            self.pointer = Some(point);
            let closed = self
                .help_dialog
                .as_mut()
                .is_some_and(|dialog| dialog.release(Some(point), self.view.size));
            return if closed {
                self.close_help()
            } else {
                Outcome::redraw()
            };
        }
        if self.edit_bio_dialog.is_some() {
            self.pointer = Some(point);
            return self.edit_bio_release(Some(point));
        }
        if self.budget_dialog.is_some() {
            let _ = self.release_background_captures();
            return self.budget_release(Some(point));
        }
        if self.coop_lobby.is_open() {
            let _ = self.release_background_captures();
            self.pointer = Some(point);
            let snap = self.coop_snapshot();
            let size = [
                self.view.size[0].max(1) as u32,
                self.view.size[1].max(1) as u32,
            ];
            let cmd = self.coop_lobby.pointer_up(size, &snap, point[0], point[1]);
            return match cmd {
                Some(cmd) => self.execute_coop_ui_command(cmd),
                None => Outcome::redraw(),
            };
        }
        // The notice's own button capture is released by it, not dropped
        // with the background's, and before the co-op status buttons it is
        // drawn over.
        if self.picker_notice_open() {
            return self.picker_notice_release(Some(point));
        }
        if let Some(action) = self.coop_overlay_buttons.release(Some(point)) {
            self.hud.play(crate::hud::CLICK);
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
            return self.execute_coop_overlay_action(action);
        }
        if self.shop_dialog.is_open() {
            let _ = self.release_background_captures();
            self.pointer = Some(point);
            let cmd = self.shop_snapshot.as_ref().and_then(|snap| {
                let size = [
                    self.view.size[0].max(1) as u32,
                    self.view.size[1].max(1) as u32,
                ];
                self.shop_dialog.pointer_up(size, snap, point[0], point[1])
            });
            return match cmd {
                Some(cmd) => self.execute_shop_command(cmd),
                None => Outcome::redraw(),
            };
        }
        if self.phonebook_dialog.is_open() {
            let _ = self.release_background_captures();
            self.pointer = Some(point);
            let cmd = self.phonebook_snapshot.as_ref().and_then(|snap| {
                let size = [
                    self.view.size[0].max(1) as u32,
                    self.view.size[1].max(1) as u32,
                ];
                self.phonebook_dialog
                    .pointer_up(size, snap, point[0], point[1])
            });
            return match cmd {
                Some(cmd) => self.execute_phonebook_command(cmd),
                None => Outcome::redraw(),
            };
        }
        if self.book_dialog.is_open() {
            let _ = self.release_background_captures();
            self.pointer = Some(point);
            let cmd = self.book_snapshot.as_ref().and_then(|snap| {
                let size = [
                    self.view.size[0].max(1) as u32,
                    self.view.size[1].max(1) as u32,
                ];
                self.book_dialog.pointer_up(size, snap, point[0], point[1])
            });
            return match cmd {
                Some(BookCommand::PageChanged(_)) => {
                    self.hud.play(crate::hud::CLICK);
                    let sounds = self.hud.take_sounds();
                    self.keep_sounds(sounds);
                    Outcome::redraw()
                }
                Some(BookCommand::ScrollLines(delta)) => {
                    if self.book_scroll_lines(delta) {
                        self.hud.play(crate::hud::CLICK);
                        let sounds = self.hud.take_sounds();
                        self.keep_sounds(sounds);
                    }
                    Outcome::redraw()
                }
                Some(BookCommand::Close) => self.book_close(),
                None => Outcome::redraw(),
            };
        }
        if self.destination_picker.is_some() {
            let _ = self.release_background_captures();
            self.pointer = Some(point);
            let action = self
                .destination_picker
                .as_mut()
                .and_then(|picker| picker.release(self.view.size, point, self.clock_us));
            // The lot or button clicked at the press
            // ([`DestinationMapPicker::take_press_sound`]); the release only
            // errs when the answer is refused or the lot cannot be visited,
            // and a refused lot's notice opens silently.
            return match action {
                Some(DestinationPickerAction::SelectLot(lot_id)) => {
                    if !self.answer_special_panel(SpecialPanelResponse::Lot(Some(lot_id as i16))) {
                        self.hud.play(crate::hud::ERROR);
                    }
                    let sounds = self.hud.take_sounds();
                    self.keep_sounds(sounds);
                    Outcome::redraw()
                }
                Some(DestinationPickerAction::Cancel) => {
                    if !self.answer_special_panel(SpecialPanelResponse::Lot(None)) {
                        self.hud.play(crate::hud::ERROR);
                    }
                    let sounds = self.hud.take_sounds();
                    self.keep_sounds(sounds);
                    Outcome::redraw()
                }
                Some(DestinationPickerAction::Refused(refusal)) => {
                    self.open_picker_notice(refusal);
                    Outcome::redraw()
                }
                Some(DestinationPickerAction::InvalidLot) => {
                    self.hud.play(crate::hud::ERROR);
                    let sounds = self.hud.take_sounds();
                    self.keep_sounds(sounds);
                    Outcome::redraw()
                }
                Some(DestinationPickerAction::Clicked | DestinationPickerAction::Redraw) | None => {
                    Outcome::redraw()
                }
            };
        }
        let released_slider = self.hud.release_slider(Some(point));
        let (released_saves, open_saves) = self.hud.release_saves_button(Some(point));
        if open_saves {
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
            return Outcome {
                redraw: true,
                open_save_manager: true,
                ..Outcome::default()
            };
        }
        let (released_coop, open_coop) = self.hud.release_coop_button(Some(point));
        if open_coop {
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
            self.open_coop_lobby(None);
            return Outcome {
                redraw: true,
                open_coop_lobby: true,
                ..Outcome::default()
            };
        }
        let (released_camera, camera_cmd) = self
            .hud
            .release_camera_strip((!self.has_dialog()).then_some(point));
        if let Some(cmd) = camera_cmd {
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
            return match cmd {
                CameraCommand::OpenPhotoAlbum => Outcome {
                    redraw: true,
                    open_photo_album: true,
                    ..Outcome::default()
                },
                CameraCommand::SetSize(_)
                | CameraCommand::SetQuality(_)
                | CameraCommand::Help(_) => Outcome::redraw(),
            };
        }
        let (released_action, action_cmd) = self.hud.release_options_action(Some(point));
        if let Some(command) = action_cmd {
            let outcome = self.command(command, None);
            if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
                self.blink_dirty = true;
            }
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
            return outcome;
        }
        let (released_dialog, dialog_cmd) = self.hud.release_dialog(Some(point));
        // A press on a non-modal dialog is released there too: it never
        // reaches a pie menu, a held object or a tool under the dialog.
        let dialog_owned = self.hud.take_non_modal_press();
        if let Some(command) = dialog_cmd {
            let outcome = self.command(command, None);
            if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
                self.blink_dirty = true;
            }
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
            return outcome;
        }
        if dialog_owned {
            return Outcome::redraw();
        }
        if !self.in_view(point) {
            let mut out = self.release_outside();
            out.redraw |= released_slider
                || released_saves
                || released_coop
                || released_camera
                || released_action
                || released_dialog;
            return out;
        }
        if matches!(self.hud.controls.mode, Mode::Buy | Mode::Build)
            && let Some(anchor) = self.buy_dragging
        {
            // `+0x64`, `+0x68`: the ordinary press wrote its point; the
            // door/window drag's press left the last one.
            let from = if self.wall_sale_press.take() == Some(anchor) {
                self.buy_anchor.unwrap_or(anchor)
            } else {
                anchor
            };
            self.buy_anchor = Some(from);
            // Dropping a held object onto an open Camera sub-strip cancels the
            // drag safely without committing a placement behind the HUD.
            if self
                .hud
                .camera_strip_rect()
                .is_some_and(|r| r.contains(point[0], point[1]))
            {
                self.buy_dragging = None;
                self.buy_commit_on_release = false;
                return Outcome::redraw();
            }
            // Dropping a held existing object onto the visible `cWinDisposePopup`
            // (`0x66b25c`) in Buy or Build Mode sells/disposes it (`0x50d047` →
            // `0x4cf97a` → `0x487e18`). Dropping an unpaid Buy catalog preview
            // onto the Buy catalog strip cancels it without charging.
            let holding_existing = self.buy_cursor.as_ref().is_some_and(BuyCursor::is_existing)
                || self
                    .coop_buy_preview
                    .as_ref()
                    .is_some_and(|p| p.existing_object_id.is_some());
            let over_dispose = !self.hud.camera_strip_open()
                && if holding_existing {
                    self.hud.over_dispose_popup(self.view.size, point)
                } else {
                    self.hud.controls.mode == Mode::Buy
                        && self.hud.over_buy_catalog(self.view.size, point)
                };
            if over_dispose && (self.buy_cursor.is_some() || self.coop_buy_preview.is_some()) {
                self.buy_dragging = None;
                self.buy_commit_on_release = false;
                self.sell_held();
                return Outcome::redraw();
            }
            // Native `0x4864f0` invokes `OnMouseMove` with the release
            // coordinates before evaluating the drag threshold (`dx^2 + dy^2
            // >= 4`) and `[tool + 0x81]` commit flag.
            self.pointer = Some(point);
            self.hover_buy(point);
            self.buy_dragging = None;
            // `0x48654d`: with Control held and a door or window in hand,
            // the release sells the wall object under the pointer and
            // places nothing.
            if let Some(outcome) = self.release_wall_sale(point) {
                self.buy_commit_on_release = false;
                return outcome;
            }
            let dx = point[0] - from[0];
            let dy = point[1] - from[1];
            let dragged = dx * dx + dy * dy >= 4;
            let should_commit = self.buy_commit_on_release || dragged;
            self.buy_commit_on_release = false;
            if should_commit {
                return self.commit_buy(point, anchor);
            }
            return Outcome::redraw();
        }
        if self.hud.controls.mode == Mode::Build && self.build_drag.is_some() {
            return self.release_build(point);
        }
        if self.has_dialog() || self.hud.menu.is_none() {
            return Outcome {
                redraw: released_slider
                    || released_saves
                    || released_coop
                    || released_camera
                    || released_action
                    || released_dialog,
                ..Outcome::default()
            };
        }
        self.pointer = Some(point);
        let mut redraw = self.hud.hover(point);
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        redraw |= self.highlight(point);
        let now_ms = (self.clock_us / 1_000) as u32;
        let will_choose = self.hud.menu.as_ref().is_some_and(|m| m.will_choose(point));
        if !will_choose {
            let was_held = self.hud.menu.as_ref().is_some_and(|m| m.held());
            let (release, command) = self.hud.release_menu_at(point, now_ms);
            debug_assert_eq!((release, command), (menu::Release::Settled, None));
            return Outcome {
                redraw: redraw || was_held,
                ..Outcome::default()
            };
        }
        let _ = self.note.take();
        // Choosing an entry checks it again first (0x5eb433 -> 0x5eb62a
        // -> event 0xe -> 0x48df28).
        if let Some(entry) = self.hud.menu.as_ref().and_then(|m| m.highlighted(point)) {
            self.check_entry(entry);
        }
        // A failed check's note stays in front of what the choice says.
        let failed = self.note.take();
        let menu = self.hud.menu.clone();
        // A choice made with Shift held keeps the pie open, whether the
        // action is queued or refused (0x48dd67: `GetKeyState(VK_SHIFT) < 0`
        // skips the close `vf+0x26c` on both paths). It is the local
        // interface's alone: in co-op the pick is still only sent.
        let keep_open = self.shift_held;
        let (release, command) = self.hud.release_menu_keeping(point, now_ms, keep_open);
        if release == menu::Release::Stays
            && let Some(warped) = self.hud.menu.as_ref().and_then(Menu::pending_pointer)
        {
            self.pointer = Some(warped);
        }
        // The kept menu's highlighted entry stays as it was (`[+0xd4]`), so
        // no new hover check runs for it.
        if !(keep_open && matches!(release, menu::Release::Chose(_))) {
            self.highlighted = None;
        }
        let outcome = match command {
            Some(command) => {
                if let Command::ChooseInteraction { sim, .. } = &command {
                    let origin = menu.as_ref().and_then(Menu::main_center).unwrap_or(point);
                    self.hud.set_queue_origin(Some(*sim), origin);
                }
                self.command(command, menu.as_ref())
            }
            None => Outcome::redraw(),
        };
        self.settle_floor_marker();
        if let Some(failed) = failed {
            self.note = Some(match self.note.take() {
                Some(note) => format!("{failed} {note}"),
                None => failed,
            });
        }
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        outcome
    }

    /// A left release while the pointer is outside the window (after
    /// [`Game::leave`]): ends slider/dialog capture without activating, cancels
    /// a Buy Mode drag, settles an opening press on a moved menu, or closes the
    /// pie without checking or choosing any entry.
    pub fn release_outside(&mut self) -> Outcome {
        let held = self.hud.controls.pointer_down.take().is_some();
        let mut outcome = self.release_outside_held();
        outcome.redraw |= held;
        outcome
    }

    /// [`Game::release_outside`] once the HUD's held button is let go.
    fn release_outside_held(&mut self) -> Outcome {
        self.lift_pie_repress_button();
        if let Some(dialog) = self.help_dialog.as_mut().filter(|dialog| dialog.is_open()) {
            dialog.release(None, self.view.size);
            return Outcome::redraw();
        }
        if self.edit_bio_dialog.is_some() {
            return self.edit_bio_release(None);
        }
        if self.budget_dialog.is_some() {
            return self.budget_release(None);
        }
        if self.coop_lobby.is_open() {
            // The lobby took the press ([`Game::press`]): its capture ends
            // here without activating a control, and nothing under it
            // (a notice over the picker, the picker) sees the release.
            let snap = self.coop_snapshot();
            let size = [
                self.view.size[0].max(1) as u32,
                self.view.size[1].max(1) as u32,
            ];
            let _ = self.coop_lobby.pointer_up(size, &snap, i32::MIN, i32::MIN);
            return Outcome::redraw();
        }
        let _ = self.coop_overlay_buttons.release(None);
        if self.picker_notice_open() {
            return self.picker_notice_release(None);
        }
        if let Some(picker) = &mut self.destination_picker {
            let redraw = picker.leave(self.clock_us);
            return Outcome {
                redraw,
                ..Outcome::default()
            };
        }
        let released_slider = self.hud.release_slider(None);
        let (released_saves, _) = self.hud.release_saves_button(None);
        let (released_coop, _) = self.hud.release_coop_button(None);
        let (released_camera, _) = self.hud.release_camera_strip(None);
        let (released_action, _) = self.hud.release_options_action(None);
        let (released_dialog, _) = self.hud.release_dialog(None);
        if self.hud.take_non_modal_press() {
            // The press was the non-modal dialog's: what is under it (a pie
            // menu, a drag) never sees its release.
            return Outcome::redraw();
        }
        if self.buy_dragging.take().is_some() {
            self.buy_commit_on_release = false;
            let redraw = self.hide_buy_cursor()
                || released_slider
                || released_saves
                || released_coop
                || released_camera
                || released_action
                || released_dialog;
            return Outcome {
                redraw,
                ..Outcome::default()
            };
        }
        if self.build_drag.take().is_some() {
            self.build_preview_shape = None;
            let _ = self.hide_build_cursor();
            return Outcome::redraw();
        }
        if self.has_dialog() || self.hud.menu.is_none() {
            return Outcome {
                redraw: released_slider
                    || released_saves
                    || released_coop
                    || released_camera
                    || released_action
                    || released_dialog,
                ..Outcome::default()
            };
        }
        self.pointer = None;
        self.highlighted = None;
        let redraw = self.hud.leave();
        let was_held = self.hud.menu.as_ref().is_some_and(|m| m.held());
        match self.hud.release_menu_outside() {
            menu::Release::Settled => Outcome {
                redraw: redraw || was_held,
                ..Outcome::default()
            },
            menu::Release::Closed => {
                let _ = self.note.take();
                self.settle_floor_marker();
                Outcome::redraw()
            }
            menu::Release::Chose(_) | menu::Release::Stays => unreachable!(),
        }
    }

    /// The pointer left the window: it is on no object, button, portrait
    /// or pie entry, so coming back onto an entry checks it again. True
    /// if the frame changes.
    pub fn leave(&mut self) -> bool {
        let pointed_before = self.pointed();
        let mut modal_or_overlay_changed = self
            .pointer
            .and_then(|p| self.coop_overlay_buttons.hit(p))
            .is_some();
        modal_or_overlay_changed |= self.coop_lobby.clear_hover();
        modal_or_overlay_changed |= self.shop_dialog.clear_hover();
        modal_or_overlay_changed |= self.phonebook_dialog.clear_hover();
        modal_or_overlay_changed |= self.book_dialog.clear_hover();
        self.pointer = None;
        self.highlighted = None;
        if let Some(dialog) = self.help_dialog.as_mut().filter(|dialog| dialog.is_open()) {
            return dialog.leave() || modal_or_overlay_changed;
        }
        if self.edit_bio_dialog.is_some() {
            return self.edit_bio_hover(None);
        }
        if let Some(dialog) = self.budget_dialog.as_mut() {
            return dialog.leave() || modal_or_overlay_changed;
        }
        if self.picker_notice_open() {
            return self.hud.hover_dialog(None) || modal_or_overlay_changed;
        }
        if let Some(picker) = &mut self.destination_picker {
            return picker.leave(self.clock_us) || modal_or_overlay_changed;
        }
        let mut redraw = self.hud.leave() || modal_or_overlay_changed;
        redraw |= self.drawn_camera.walls == Walls::Cutaway
            && self.drawn_camera.focus.tool.is_some()
            && self.drawn_camera.focus.pointer.is_some();
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        if self.hud.controls.mode == Mode::Buy {
            if self.buy_dragging.is_none() {
                redraw |= self.hide_buy_cursor();
            }
            redraw || self.pointed() != pointed_before
        } else if self.hud.controls.mode == Mode::Build {
            if self.buy_dragging.is_none() {
                redraw |= self.hide_buy_cursor();
            }
            if self.build_drag.is_none() {
                redraw |= self.hide_build_cursor();
            }
            redraw || self.pointed() != pointed_before
        } else {
            self.follow() || redraw || self.pointed() != pointed_before
        }
    }
}
